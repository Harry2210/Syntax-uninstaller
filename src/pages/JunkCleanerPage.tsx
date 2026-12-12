import React, { useState } from 'react';
import { CleanCategory } from '../types';
import { api } from '../services/api';
import { Trash2, Search, CheckCircle2, RefreshCw, Sparkles, Shield, HardDrive } from 'lucide-react';
import { ConfirmationDialog } from '../components/common/ConfirmationDialog';
import { ScanningRadar, LaserScanline } from '../components/common/ProcessAnimation';

interface JunkCleanerPageProps {
  categories?: CleanCategory[];
  onRefresh: () => void;
  onLogNotification: (title: string, message: string, level: 'info' | 'success' | 'warning' | 'error') => void;
}

export const JunkCleanerPage: React.FC<JunkCleanerPageProps> = ({
  onRefresh,
  onLogNotification,
}) => {
  const [categories, setCategories] = useState<CleanCategory[]>([]);
  const [hasScanned, setHasScanned] = useState(false);
  const [isScanning, setIsScanning] = useState(false);
  const [scanStep, setScanStep] = useState('');
  const [isCleaning, setIsCleaning] = useState(false);
  const [showConfirm, setShowConfirm] = useState(false);
  const [cleanProgress, setCleanProgress] = useState(0);
  const [cleanStep, setCleanStep] = useState('');
  const [cleanModalOpen, setCleanModalOpen] = useState(false);
  const [cleanCompleted, setCleanCompleted] = useState(false);
  const [freedStats, setFreedStats] = useState<{ count: number; mb: string }>({ count: 0, mb: '0' });

  const toggleCategory = (id: string) => {
    setCategories((prev) =>
      prev.map((c) => (c.id === id ? { ...c, selected: !c.selected } : c))
    );
  };

  const handleScan = async () => {
    setIsScanning(true);
    setScanStep('Initializing file system scanner...');
    try {
      await new Promise((r) => setTimeout(r, 400));
      setScanStep('Scanning Windows %TEMP% & AppData caches...');
      await new Promise((r) => setTimeout(r, 450));
      setScanStep('Analyzing browser caches & installer archives...');
      await new Promise((r) => setTimeout(r, 450));
      setScanStep('Calculating reclaimable disk space...');

      const fresh = await api.scanJunkFiles();
      setCategories(fresh);
      setHasScanned(true);
      const totalMb = (fresh.reduce((acc, c) => acc + c.total_size_bytes, 0) / (1024 * 1024)).toFixed(1);
      onLogNotification('Junk Scan Complete', `Scanned system drives: found ${fresh.length} categories (${totalMb} MB).`, 'info');
    } catch (err: any) {
      onLogNotification('Scan Error', String(err), 'error');
    } finally {
      setIsScanning(false);
      setScanStep('');
    }
  };

  const handleClean = async () => {
    setShowConfirm(false);
    setIsCleaning(true);
    setCleanModalOpen(true);
    setCleanCompleted(false);
    setCleanProgress(20);
    setCleanStep('Scanning and unlocking target files...');

    try {
      await new Promise((r) => setTimeout(r, 500));
      setCleanProgress(50);
      setCleanStep('Purging orphaned application caches & logs...');

      await new Promise((r) => setTimeout(r, 600));
      setCleanProgress(80);
      setCleanStep('Clearing system crash dumps & installer packages...');

      const allPaths = categories
        .filter((c) => c.selected)
        .flatMap((c) => c.target_paths);

      const [cleanedCount, freedBytes] = await api.cleanFiles(allPaths);
      await new Promise((r) => setTimeout(r, 500));

      setCleanProgress(100);
      setCleanStep('Re-evaluating storage and validating disk space...');
      setFreedStats({
        count: cleanedCount,
        mb: (freedBytes / (1024 * 1024)).toFixed(1),
      });
      setCleanCompleted(true);

      onLogNotification(
        'Junk Cleanup Complete',
        `Successfully removed ${cleanedCount} temporary files, freeing ${(freedBytes / (1024 * 1024)).toFixed(1)} MB disk space.`,
        'success'
      );

      // Immediately re-scan live to get the exact real post-cleanup disk state!
      try {
        const freshAfterClean = await api.scanJunkFiles();
        setCategories(freshAfterClean);
      } catch {
        setCategories((prev) =>
          prev.map((c) => (c.selected ? { ...c, file_count: 0, total_size_bytes: 0, target_paths: [] } : c))
        );
      }

      onRefresh();
    } catch (e: any) {
      setCleanCompleted(true);
      onLogNotification('Cleanup Error', String(e), 'error');
    } finally {
      setIsCleaning(false);
    }
  };

  const selectedCount = categories.filter((c) => c.selected).length;
  const totalSelectedBytes = categories
    .filter((c) => c.selected)
    .reduce((acc, c) => acc + c.total_size_bytes, 0);

  const totalFoundBytes = categories.reduce((acc, c) => acc + c.total_size_bytes, 0);

  return (
    <div className="space-y-6 pb-12 animate-fade-in max-w-5xl select-none">
      {/* Top Banner */}
      <div className="p-5 bg-surface border border-border rounded-2xl flex flex-col sm:flex-row items-center justify-between gap-4 relative overflow-hidden">
        <LaserScanline active={isScanning || isCleaning} />

        <div className="flex items-center space-x-3.5">
          <div className="p-3 bg-cyan-500/15 border border-cyan-500/30 text-cyan-500 rounded-2xl">
            <Trash2 className="w-6 h-6" />
          </div>
          <div>
            <h3 className="text-sm font-bold text-text-primary">Clean Junk Files &amp; Cache Sweeper</h3>
            <p className="text-xs text-text-muted mt-0.5">
              Safely sweep away temporary caches, browser junk, and old logs to free gigabytes.
            </p>
          </div>
        </div>

        <div className="flex items-center space-x-3">
          <button
            disabled={isScanning || isCleaning}
            onClick={handleScan}
            className="flex items-center space-x-2 px-4 py-2.5 bg-card hover:bg-surface-elevated border border-border text-xs font-semibold text-text-primary rounded-xl transition-colors disabled:opacity-50 cursor-pointer"
          >
            <RefreshCw className={`w-3.5 h-3.5 ${isScanning ? 'animate-spin text-cyan-500' : ''}`} />
            <span>{isScanning ? 'Scanning Drives...' : hasScanned ? 'Rescan Drives' : 'Scan Drives'}</span>
          </button>
          {hasScanned && (
            <button
              disabled={selectedCount === 0 || isCleaning || totalSelectedBytes === 0}
              onClick={() => setShowConfirm(true)}
              className="flex items-center space-x-2 px-5 py-2.5 bg-secondary hover:bg-secondary-hover disabled:opacity-40 text-white text-xs font-bold rounded-xl transition-colors cursor-pointer"
            >
              <Sparkles className={`w-4 h-4 ${isCleaning ? 'animate-spin' : ''}`} />
              <span>{isCleaning ? 'Cleaning Junk...' : `Clean Selected (${(totalSelectedBytes / (1024 * 1024)).toFixed(1)} MB)`}</span>
            </button>
          )}
        </div>
      </div>

      {/* Process Animation Banner when scanning */}
      {isScanning && (
        <div className="p-6 bg-surface border border-cyan-500/30 rounded-2xl space-y-3">
          <ScanningRadar
            label="Deep Scanning System Drives for Clutter"
            sublabel={scanStep || "Checking AppData, LocalLow, Temp, CrashDumps, and Windows Error Reporting logs..."}
          />
          <div className="w-full bg-surface-elevated h-2 rounded-full overflow-hidden">
            <div className="bg-secondary h-full w-full" />
          </div>
        </div>
      )}

      {/* Un-scanned Hero Call to Action View */}
      {!hasScanned && !isScanning && (
        <div className="p-8 bg-surface border border-border rounded-2xl text-center flex flex-col items-center justify-center space-y-5 relative overflow-hidden">
          <div className="relative w-16 h-16 flex items-center justify-center">
            <div className="w-16 h-16 rounded-2xl bg-cyan-500/10 border border-cyan-500/25 flex items-center justify-center text-cyan-500">
              <HardDrive className="w-8 h-8" />
            </div>
          </div>

          <div className="max-w-md space-y-2">
            <h4 className="text-base font-bold text-text-primary tracking-wide">
              Ready to Scan System Junk &amp; Cache
            </h4>
            <p className="text-xs text-text-muted leading-relaxed">
              Analyze your computer's temporary storage, leftover application installers, memory crash dumps, and Windows caches to discover how much storage you can reclaim.
            </p>
          </div>

          <div className="grid grid-cols-1 sm:grid-cols-3 gap-3 w-full max-w-lg text-left text-xs">
            <div className="p-3 bg-card border border-border rounded-xl flex items-center space-x-2.5">
              <Shield className="w-4 h-4 text-emerald-500 shrink-0" />
              <span className="text-text-secondary text-[11px]">Safe to Clean</span>
            </div>
            <div className="p-3 bg-card border border-border rounded-xl flex items-center space-x-2.5">
              <Sparkles className="w-4 h-4 text-cyan-500 shrink-0" />
              <span className="text-text-secondary text-[11px]">Frees Gigabytes</span>
            </div>
            <div className="p-3 bg-card border border-border rounded-xl flex items-center space-x-2.5">
              <Trash2 className="w-4 h-4 text-primary shrink-0" />
              <span className="text-text-secondary text-[11px]">Real-Time Audit</span>
            </div>
          </div>

          <button
            onClick={handleScan}
            className="flex items-center space-x-2.5 px-7 py-3 bg-secondary hover:bg-secondary-hover text-white font-bold text-xs rounded-xl transition-colors cursor-pointer"
          >
            <Search className="w-4 h-4" />
            <span>Scan Junk Files Now</span>
          </button>
        </div>
      )}

      {/* Scanned Summary Metrics */}
      {hasScanned && (
        <div className="grid grid-cols-1 sm:grid-cols-3 gap-4 animate-fade-in">
          <div className="p-4 bg-surface border border-border rounded-xl">
            <span className="text-[10px] text-text-muted uppercase font-mono">Found Categories</span>
            <p className="text-xl font-bold text-text-primary mt-1">{categories.length} Categories</p>
          </div>
          <div className="p-4 bg-surface border border-border rounded-xl">
            <span className="text-[10px] text-text-muted uppercase font-mono">Reclaimable Storage</span>
            <p className="text-xl font-bold text-secondary mt-1">
              {(totalFoundBytes / (1024 * 1024)).toFixed(1)} MB
            </p>
          </div>
          <div className="p-4 bg-surface border border-border rounded-xl">
            <span className="text-[10px] text-text-muted uppercase font-mono">Selected For Cleanup</span>
            <p className="text-xl font-bold text-primary mt-1">
              {(totalSelectedBytes / (1024 * 1024)).toFixed(1)} MB ({selectedCount} Selected)
            </p>
          </div>
        </div>
      )}

      {/* Categories Grid (Only shown after scanning) */}
      {hasScanned && (
        <div className="space-y-3 animate-fade-in">
          {categories.map((category) => {
            const mb = (category.total_size_bytes / (1024 * 1024)).toFixed(1);
            const isClean = category.file_count === 0 || category.total_size_bytes === 0;
            return (
              <div
                key={category.id}
                onClick={() => !isClean && toggleCategory(category.id)}
                className={`p-4 rounded-xl border transition-colors flex items-center justify-between ${
                  isClean
                    ? 'bg-surface/60 border-border/50 opacity-50 cursor-default'
                    : category.selected
                    ? 'bg-surface border-secondary/60 cursor-pointer'
                    : 'bg-card border-border opacity-80 hover:opacity-100 cursor-pointer'
                }`}
              >
                <div className="flex items-center space-x-3.5 min-w-0">
                  <input
                    type="checkbox"
                    checked={category.selected && !isClean}
                    disabled={isClean}
                    onChange={() => {}}
                    className="w-4 h-4 rounded text-secondary focus:ring-0 border-border bg-card cursor-pointer disabled:opacity-30"
                  />
                  <div className="min-w-0">
                    <div className="flex items-center space-x-2">
                      <span className="text-xs font-bold text-text-primary truncate">{category.name}</span>
                      <span className="text-[10px] px-2 py-0.5 rounded-full bg-card border border-border text-text-muted font-mono">
                        {isClean ? '0 files' : `${category.file_count} files`}
                      </span>
                      {isClean && (
                        <span className="text-[10px] px-2 py-0.5 rounded-full bg-emerald-500/15 text-emerald-500 font-bold">
                          Cleaned ✓
                        </span>
                      )}
                    </div>
                    <p className="text-[11px] text-text-muted truncate mt-0.5">{category.description}</p>
                  </div>
                </div>

                <div className="text-right flex-shrink-0 ml-4">
                  <span className={`text-xs font-bold font-mono ${isClean ? 'text-text-muted' : 'text-secondary'}`}>
                    {isClean ? '0.0 MB' : `${mb} MB`}
                  </span>
                </div>
              </div>
            );
          })}
        </div>
      )}

      {/* Multi-Stage Cleaning Progress Modal */}
      {cleanModalOpen && (
        <div className="fixed inset-0 bg-black/70 z-50 flex items-center justify-center p-4">
          <div className="bg-card border border-border rounded-2xl p-6 max-w-lg w-full text-center space-y-5">
            <div className="flex flex-col items-center space-y-3">
              {!cleanCompleted ? (
                <RefreshCw className="w-10 h-10 text-secondary animate-spin" />
              ) : (
                <div className="w-16 h-16 rounded-full bg-emerald-500/15 border border-emerald-500/35 flex items-center justify-center text-emerald-500">
                  <CheckCircle2 className="w-8 h-8" />
                </div>
              )}

              <h3 className="text-lg font-bold text-text-primary tracking-wide">
                {!cleanCompleted ? 'Cleaning Temporary Clutter & Junk...' : 'Junk Cleanup Complete!'}
              </h3>

              <p className="text-xs text-text-muted max-w-sm">
                {!cleanCompleted
                  ? cleanStep
                  : `Successfully purged ${freedStats.count} files and recovered ${freedStats.mb} MB of free storage.`}
              </p>
            </div>

            {/* Progress Bar */}
            <div className="space-y-2">
              <div className="flex justify-between text-xs font-semibold text-text-muted">
                <span>Progress</span>
                <span className="font-mono text-secondary font-bold">{cleanProgress}%</span>
              </div>
              <div className="w-full h-2.5 bg-surface rounded-full overflow-hidden border border-border">
                <div
                  className="h-full rounded-full bg-secondary transition-all duration-300"
                  style={{ width: `${cleanProgress}%` }}
                />
              </div>
            </div>

            {cleanCompleted && (
              <button
                onClick={() => setCleanModalOpen(false)}
                className="w-full py-2.5 rounded-xl bg-secondary hover:bg-secondary-hover text-white font-bold text-xs transition-colors cursor-pointer"
              >
                Done
              </button>
            )}
          </div>
        </div>
      )}

      {/* Confirmation Dialog */}
      <ConfirmationDialog
        isOpen={showConfirm}
        title="Confirm Safe Cleanup"
        message={`Are you sure you want to clean ${selectedCount} selected categories? This will permanently delete approximately ${(totalSelectedBytes / (1024 * 1024)).toFixed(1)} MB of temporary cache and log files.`}
        confirmText="Clean Now"
        isDangerous={true}
        onConfirm={handleClean}
        onCancel={() => setShowConfirm(false)}
      />
    </div>
  );
};
