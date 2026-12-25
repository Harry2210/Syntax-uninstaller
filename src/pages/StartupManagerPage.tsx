import React, { useEffect, useState, useMemo } from 'react';
import { StartupItem } from '../types';
import { api } from '../services/api';
import { ApplicationIcon } from '../components/common/ApplicationIcon';
import {
  Cpu,
  Search,
  Timer,
  CheckCircle2,
  XCircle,
  RefreshCw,
  Zap,
  Sliders,
  AlertTriangle,
  ArrowUpDown,
  Filter,
  Trash2,
} from 'lucide-react';
import { ConfirmationDialog } from '../components/common/ConfirmationDialog';

interface StartupManagerPageProps {
  items: StartupItem[];
  onRefresh: () => void;
  onLogNotification: (title: string, message: string, level: 'info' | 'success' | 'warning' | 'error') => void;
}

type FilterTab = 'all' | 'enabled' | 'disabled';

export const StartupManagerPage: React.FC<StartupManagerPageProps> = ({
  items,
  onRefresh,
  onLogNotification,
}) => {
  const [search, setSearch] = useState('');
  const [activeTab, setActiveTab] = useState<FilterTab>('all');
  const [startupItems, setStartupItems] = useState<StartupItem[]>(items);
  const [isRefreshing, setIsRefreshing] = useState(false);
  const [biosTime, setBiosTime] = useState<number>(12.0);
  const [removeCandidate, setRemoveCandidate] = useState<StartupItem | null>(null);
  const [isRemoving, setIsRemoving] = useState(false);

  // Sync prop changes
  useEffect(() => {
    setStartupItems(items);
  }, [items]);

  // Load actual Last BIOS POST time
  useEffect(() => {
    api.getLastBiosTime().then((time) => {
      if (time > 0) setBiosTime(time);
    });
  }, []);

  const handleRefresh = async () => {
    setIsRefreshing(true);
    try {
      const fresh = await api.getStartupItems();
      setStartupItems(fresh);
      const time = await api.getLastBiosTime();
      if (time > 0) setBiosTime(time);
      onRefresh();
    } finally {
      setTimeout(() => setIsRefreshing(false), 400);
    }
  };

  const handleToggle = async (item: StartupItem) => {
    const nextState = !item.enabled;

    // Optimistic UI update
    setStartupItems((prev) =>
      prev.map((i) =>
        i.id === item.id
          ? {
              ...i,
              enabled: nextState,
              impact: nextState ? (i.impact === 'None' ? 'Low' : i.impact) : 'None',
            }
          : i
      )
    );

    try {
      await api.toggleStartupItem(item.id, nextState);
      onLogNotification(
        nextState ? 'Startup App Enabled' : 'Startup App Disabled',
        `${item.name} is now ${nextState ? 'enabled' : 'disabled'} for Windows boot.`,
        nextState ? 'info' : 'success'
      );
      if (onRefresh) onRefresh();
    } catch (err: unknown) {
      // Revert if error
      setStartupItems((prev) =>
        prev.map((i) => (i.id === item.id ? { ...i, enabled: item.enabled } : i))
      );
      const msg = typeof err === 'string' ? err : err instanceof Error ? err.message : 'Administrator privileges required to toggle system-wide startup apps. Please run as Administrator.';
      onLogNotification('Permission Required', msg, 'warning');
    }
  };

  const handleRemove = async () => {
    if (!removeCandidate) return;
    const item = removeCandidate;
    setRemoveCandidate(null);
    setIsRemoving(true);
    try {
      await api.removeStartupItem(item.id, item.command);
      onLogNotification('Startup Entry Removed', `${item.name} was removed from Windows startup.`, 'success');
      await handleRefresh();
    } catch (err: unknown) {
      onLogNotification('Startup Cleanup Failed', String(err), 'error');
    } finally {
      setIsRemoving(false);
    }
  };

  const isRealStartupItem = (item: StartupItem) => {
    const nameLower = item.name.trim().toLowerCase();
    const cmdLower = item.command.trim().toLowerCase();
    return (
      nameLower !== 'desktop' &&
      nameLower !== 'desktop.ini' &&
      !cmdLower.endsWith('desktop.ini') &&
      !cmdLower.endsWith('thumbs.db')
    );
  };

  const validItems = useMemo(() => startupItems.filter(isRealStartupItem), [startupItems]);
  const enabledCount = validItems.filter((i) => i.enabled).length;
  const disabledCount = validItems.filter((i) => !i.enabled).length;

  const filteredItems = useMemo(() => {
    const q = search.trim().toLowerCase();
    return validItems.filter((item) => {
      if (activeTab === 'enabled' && !item.enabled) return false;
      if (activeTab === 'disabled' && item.enabled) return false;

      if (!q) return true;
      return (
        item.name.toLowerCase().includes(q) ||
        (item.publisher && item.publisher.toLowerCase().includes(q)) ||
        item.command.toLowerCase().includes(q)
      );
    });
  }, [validItems, activeTab, search]);

  return (
    <div className="space-y-4 pb-12 animate-fade-in max-w-5xl select-none">
      {/* Top Header Card */}
      <div className="p-5 bg-surface border border-border rounded-2xl flex flex-col md:flex-row items-center justify-between gap-4">
        <div className="flex items-center space-x-3.5">
          <div className="w-11 h-11 rounded-2xl bg-amber-500/15 border border-amber-500/30 flex items-center justify-center text-amber-500 flex-shrink-0">
            <Cpu className="w-6 h-6" />
          </div>
          <div>
            <div className="flex items-center space-x-2.5">
              <h2 className="text-base font-bold text-text-primary tracking-wide">
                Startup Apps
              </h2>
              <span className="text-[11px] font-semibold px-2 py-0.5 rounded-full bg-card border border-border text-text-secondary">
                Speed Up PC
              </span>
            </div>
            <p className="text-xs text-text-muted mt-0.5 leading-relaxed">
              Control apps that launch on Windows boot. Disabling unneeded startup items reduces startup lag.
            </p>
          </div>
        </div>

        {/* Right side: Last BIOS time & refresh */}
        <div className="flex items-center space-x-3 flex-shrink-0 w-full md:w-auto justify-between md:justify-end">
          <div className="flex items-center space-x-2 px-3.5 py-2 rounded-xl bg-card border border-border">
            <Timer className="w-4 h-4 text-secondary" />
            <div className="text-right">
              <div className="text-[10px] text-text-muted font-medium">Last BIOS time</div>
              <div className="text-xs font-mono font-bold text-text-primary">
                {biosTime.toFixed(1)} seconds
              </div>
            </div>
          </div>

          <button
            onClick={handleRefresh}
            disabled={isRefreshing}
            className="p-2.5 rounded-xl bg-card hover:bg-surface-elevated text-text-secondary hover:text-text-primary border border-border transition-colors"
            title="Refresh startup applications"
          >
            <RefreshCw className={`w-4 h-4 ${isRefreshing ? 'animate-spin text-secondary' : ''}`} />
          </button>
        </div>
      </div>

      {/* Filter Tabs and Search Bar */}
      <div className="flex flex-col sm:flex-row items-center justify-between gap-3">
        <div className="flex items-center space-x-1.5 p-1 bg-surface border border-border rounded-xl w-full sm:w-auto">
          <button
            onClick={() => setActiveTab('all')}
            className={`px-3 py-1.5 rounded-lg text-xs font-bold transition-colors ${
              activeTab === 'all'
                ? 'bg-primary text-white'
                : 'text-text-muted hover:text-text-primary hover:bg-card'
            }`}
          >
            All <span className="font-mono text-[10px] ml-1 opacity-80">({validItems.length})</span>
          </button>

          <button
            onClick={() => setActiveTab('enabled')}
            className={`px-3 py-1.5 rounded-lg text-xs font-bold transition-colors ${
              activeTab === 'enabled'
                ? 'bg-emerald-600 text-white'
                : 'text-text-muted hover:text-text-primary hover:bg-card'
            }`}
          >
            Enabled <span className="font-mono text-[10px] ml-1 opacity-80">({enabledCount})</span>
          </button>

          <button
            onClick={() => setActiveTab('disabled')}
            className={`px-3 py-1.5 rounded-lg text-xs font-bold transition-colors ${
              activeTab === 'disabled'
                ? 'bg-slate-600 text-white'
                : 'text-text-muted hover:text-text-primary hover:bg-card'
            }`}
          >
            Disabled <span className="font-mono text-[10px] ml-1 opacity-80">({disabledCount})</span>
          </button>
        </div>

        <div className="relative w-full sm:w-80">
          <Search className="w-4 h-4 absolute left-3 top-1/2 -translate-y-1/2 text-text-muted" />
          <input
            type="text"
            value={search}
            onChange={(e) => setSearch(e.target.value)}
            placeholder="Search startup apps..."
            className="w-full bg-surface border border-border rounded-xl pl-9 pr-3 py-2 text-xs text-text-primary placeholder-text-muted focus:outline-none focus:border-primary transition-colors"
          />
        </div>
      </div>

      {/* Table View */}
      <div className="bg-card border border-border rounded-2xl overflow-hidden">
        <div className="grid grid-cols-12 gap-3 px-5 py-3 border-b border-border bg-surface text-[11px] font-bold text-text-muted tracking-wider uppercase">
          <div className="col-span-5 md:col-span-4">Name</div>
          <div className="hidden md:block col-span-3">Publisher</div>
          <div className="col-span-4 md:col-span-3">Status</div>
          <div className="col-span-3 md:col-span-2 text-right">Start-up impact</div>
        </div>

        <div className="divide-y divide-border">
          {filteredItems.map((item) => {
            const isEnabled = item.enabled;

            return (
              <div
                key={item.id}
                className="grid grid-cols-12 gap-3 px-5 py-3.5 items-center hover:bg-surface/60 transition-colors text-xs group"
              >
                <div className="col-span-5 md:col-span-4 flex items-center space-x-3 min-w-0">
                  <div className="flex-shrink-0">
                    <ApplicationIcon
                      name={item.name}
                      publisher={item.publisher}
                      iconPath={item.command}
                      size="sm"
                    />
                  </div>
                  <div className="min-w-0">
                    <div className="font-bold text-text-primary truncate group-hover:text-primary transition-colors">
                      {item.name}
                    </div>
                    <div className="text-[10px] text-text-muted font-mono truncate max-w-[200px]" title={item.command}>
                      {item.location}
                    </div>
                  </div>
                </div>

                <div className="hidden md:block col-span-3 text-text-secondary truncate">
                  {item.publisher || <span className="text-text-muted">—</span>}
                </div>

                <div className="col-span-4 md:col-span-3 flex items-center space-x-3">
                  <button
                    onClick={() => handleToggle(item)}
                    className={`relative w-10 h-5 rounded-full p-0.5 transition-colors duration-200 cursor-pointer flex-shrink-0 ${
                      isEnabled
                        ? 'bg-emerald-500'
                        : 'bg-surface-elevated border border-border'
                    }`}
                    title={isEnabled ? 'Click to disable' : 'Click to enable'}
                  >
                    <div
                      className={`w-4 h-4 rounded-full bg-white shadow transform transition-transform duration-200 ${
                        isEnabled ? 'translate-x-5' : 'translate-x-0'
                      }`}
                    />
                  </button>

                  <span
                    className={`text-xs font-semibold px-2.5 py-0.5 rounded-full ${
                      isEnabled
                        ? 'bg-emerald-500/15 text-emerald-500 border border-emerald-500/30'
                        : 'bg-surface text-text-muted border border-border'
                    }`}
                  >
                    {isEnabled ? 'Enabled' : 'Disabled'}
                  </span>
                </div>

                  <div className="col-span-3 md:col-span-2 text-right flex items-center justify-end gap-2">
                  <span
                    className={`inline-block text-[11px] font-semibold px-2 py-0.5 rounded-lg ${
                      !isEnabled || item.impact === 'None'
                        ? 'text-text-muted'
                        : item.impact === 'High'
                        ? 'bg-rose-500/15 text-rose-500 border border-rose-500/30'
                        : item.impact === 'Medium'
                        ? 'bg-amber-500/15 text-amber-500 border border-amber-500/30'
                        : 'bg-cyan-500/15 text-cyan-500 border border-cyan-500/30'
                    }`}
                  >
                    {item.impact || 'None'}
                  </span>
                  <button
                    type="button"
                    disabled={isRemoving || item.item_type === 'AppX'}
                    onClick={() => setRemoveCandidate(item)}
                    title={item.item_type === 'AppX' ? 'AppX startup entries can only be disabled' : 'Remove startup entry'}
                    className="p-1.5 rounded-lg text-text-muted hover:text-danger hover:bg-danger/10 disabled:opacity-30 transition-colors"
                  >
                    <Trash2 className="w-3.5 h-3.5" />
                  </button>
                </div>
              </div>
            );
          })}

          {filteredItems.length === 0 && (
            <div className="p-8 text-center text-text-muted text-xs">
              No startup applications match your search.
            </div>
          )}
        </div>
      </div>
      <ConfirmationDialog
        isOpen={Boolean(removeCandidate)}
        title="Remove Startup Entry?"
        message={`This permanently removes ${removeCandidate?.name || 'this entry'} from Windows startup. The application itself will not be uninstalled.`}
        details={removeCandidate ? [removeCandidate.command] : []}
        confirmText="Remove Entry"
        isDangerous
        requireCheckbox
        onConfirm={handleRemove}
        onCancel={() => setRemoveCandidate(null)}
      />
    </div>
  );
};
