import React, { useState, useEffect } from 'react';
import { DebloatItem } from '../types';
import { api } from '../services/api';
import {
  ShieldAlert,
  ShieldCheck,
  RefreshCw,
  Server,
  WifiOff,
  Gamepad2,
  Bot,
  Globe,
  Power,
  Sparkles,
  Search,
  Check,
} from 'lucide-react';

interface PrivacyDebloaterPageProps {
  onRefresh?: () => void;
  onLogNotification: (title: string, message: string, level: 'info' | 'success' | 'warning' | 'error') => void;
}

export const PrivacyDebloaterPage: React.FC<PrivacyDebloaterPageProps> = ({
  onRefresh,
  onLogNotification,
}) => {
  const [items, setItems] = useState<DebloatItem[]>([]);
  const [isLoading, setIsLoading] = useState(true);

  const loadDebloatItems = async () => {
    setIsLoading(true);
    try {
      const data = await api.getDebloatItems();
      setItems(data);
    } catch (err) {
      console.error('Failed to load debloat settings:', err);
    } finally {
      setIsLoading(false);
    }
  };

  useEffect(() => {
    loadDebloatItems();
  }, []);

  const handleToggle = async (item: DebloatItem) => {
    const nextState = !item.is_shielded;
    // Optimistic UI update
    setItems((prev) =>
      prev.map((i) => (i.id === item.id ? { ...i, is_shielded: nextState } : i))
    );

    try {
      await api.setDebloatItem(item.id, nextState);
      const actionWord = nextState ? 'Disconnected & Cleaned' : 'Reconnected & Enabled';
      onLogNotification(
        `Debloatware: ${actionWord}`,
        `"${item.name}" has been ${nextState ? 'safely disconnected' : 're-enabled'}.`,
        nextState ? 'success' : 'info'
      );
      if (onRefresh) onRefresh();
    } catch (err: any) {
      // Revert state on error
      setItems((prev) =>
        prev.map((i) => (i.id === item.id ? { ...i, is_shielded: item.is_shielded } : i))
      );
      onLogNotification(
        'Debloat Error',
        String(err) || `Failed to modify ${item.name}. Administrator privileges may be required.`,
        'error'
      );
    }
  };

  const getItemIcon = (item: DebloatItem) => {
    if (item.category === 'Windows Services') {
      if (item.id === 'xbox_services') return <Gamepad2 className="w-4 h-4" />;
      if (item.id === 'location_sensor') return <WifiOff className="w-4 h-4" />;
      return <Server className="w-4 h-4" />;
    }
    if (item.category === 'Windows AI & Bloat') {
      if (item.id.includes('copilot') || item.id === 'cortana') return <Bot className="w-4 h-4" />;
      return <Sparkles className="w-4 h-4" />;
    }
    if (item.category === 'Taskbar & Search') {
      return <Search className="w-4 h-4" />;
    }
    if (item.category === 'Edge & Background') {
      return <Globe className="w-4 h-4" />;
    }
    return <ShieldCheck className="w-4 h-4" />;
  };

  return (
    <div className="space-y-6 pb-12 select-none animate-fade-in max-w-6xl">
      {/* Top Banner */}
      <div className="bg-surface border border-border rounded-2xl p-5">
        <div className="flex items-start sm:items-center space-x-4">
          <div className="w-11 h-11 rounded-xl bg-primary/15 border border-primary/30 flex items-center justify-center text-primary flex-shrink-0">
            <Power className="w-5 h-5" />
          </div>
          <div>
            <div className="flex flex-wrap items-center gap-2">
              <h1 className="text-lg font-extrabold text-text-primary tracking-tight">
                Windows Debloatware
              </h1>
              <span className="px-2.5 py-0.5 rounded-full bg-secondary/15 text-secondary text-[10px] font-bold border border-secondary/30">
                Speed Boost &amp; PC Cleaner
              </span>
              <span className="px-2.5 py-0.5 rounded-full bg-primary/15 text-primary text-[10px] font-bold border border-primary/30">
                {items.length} Options
              </span>
            </div>
            <p className="text-xs text-text-muted mt-1 max-w-2xl leading-relaxed">
              Disconnect non-essential background Windows services, silence telemetry, free RAM, and block bloatware with one click.
            </p>
          </div>
        </div>
      </div>

      {/* Debloat Rules Grid */}
      {isLoading ? (
        <div className="flex flex-col items-center justify-center p-16 space-y-3">
          <RefreshCw className="w-7 h-7 text-secondary animate-spin" />
          <p className="text-xs text-text-muted font-semibold">Inspecting Windows services and debloat policies...</p>
        </div>
      ) : items.length === 0 ? (
        <div className="bg-surface border border-border rounded-2xl p-12 text-center">
          <ShieldCheck className="w-11 h-11 text-secondary mx-auto mb-3 opacity-70" />
          <h3 className="text-sm font-bold text-text-primary">No Debloat Options Found</h3>
          <p className="text-xs text-text-muted mt-1">
            Unable to query Windows debloat policies.
          </p>
        </div>
      ) : (
        <div className="grid grid-cols-1 md:grid-cols-2 gap-3.5">
          {items.map((item) => (
            <div
              key={item.id}
              className={`rounded-xl border transition-colors p-4 flex flex-col justify-between ${
                item.is_shielded
                  ? 'bg-secondary/10 border-secondary/40'
                  : 'bg-surface border-border hover:border-primary/40'
              }`}
            >
              <div>
                <div className="flex items-start justify-between gap-3 mb-2">
                  <div className="flex items-center space-x-3">
                    <div
                      className={`w-9 h-9 rounded-xl flex items-center justify-center text-xs font-bold transition-colors flex-shrink-0 ${
                        item.is_shielded
                          ? 'bg-secondary/20 text-secondary border border-secondary/40'
                          : 'bg-card text-text-muted border border-border'
                      }`}
                    >
                      {getItemIcon(item)}
                    </div>
                    <div>
                      <div className="flex items-center space-x-2">
                        <h3 className="text-xs font-bold text-text-primary leading-tight">{item.name}</h3>
                      </div>
                      <div className="flex items-center space-x-2 mt-0.5">
                        <span className="text-[10px] text-text-muted font-medium">{item.category}</span>
                        {item.service_name && (
                          <span className="text-[9px] px-1.5 py-0.2 rounded bg-primary/15 text-primary font-mono border border-primary/30">
                            Service: {item.service_name}
                          </span>
                        )}
                      </div>
                    </div>
                  </div>

                  {/* Clean Toggle Switch */}
                  <button
                    type="button"
                    onClick={() => handleToggle(item)}
                    className={`w-11 h-6 flex items-center rounded-full p-0.5 transition-colors duration-200 cursor-pointer flex-shrink-0 ${
                      item.is_shielded
                        ? 'bg-secondary'
                        : 'bg-surface-elevated border border-border'
                    }`}
                    title={item.is_shielded ? 'Click to re-enable (Windows default)' : 'Click to disconnect & debloat'}
                  >
                    <div
                      className={`bg-white w-5 h-5 rounded-full shadow transform transition-transform duration-200 flex items-center justify-center ${
                        item.is_shielded ? 'translate-x-5' : 'translate-x-0'
                      }`}
                    >
                      {item.is_shielded && <Check className="w-3 h-3 text-teal-600 stroke-[3]" />}
                    </div>
                  </button>
                </div>

                <p className="text-xs text-text-secondary leading-relaxed mt-2">
                  {item.description}
                </p>
              </div>

              {/* Bottom Card Badges */}
              <div className="flex items-center justify-between pt-3 mt-3 border-t border-border text-[11px]">
                <div className="flex items-center space-x-2">
                  {item.recommended && (
                    <span className="px-2 py-0.5 rounded-md bg-primary/15 text-primary text-[10px] font-bold border border-primary/25">
                      Recommended
                    </span>
                  )}
                  {item.category === 'Windows Services' && (
                    <span className="px-2 py-0.5 rounded-md bg-secondary/15 text-secondary text-[10px] font-bold border border-secondary/25">
                      Windows Service
                    </span>
                  )}
                  {!item.recommended && item.category !== 'Windows Services' && (
                    <span className="px-2 py-0.5 rounded-md bg-card text-text-muted text-[10px] font-medium border border-border">
                      Optional
                    </span>
                  )}
                </div>

                <div className="flex items-center space-x-1.5">
                  <span
                    className={`px-2 py-0.5 rounded-md text-[10px] font-bold ${
                      item.is_shielded
                        ? 'bg-emerald-500/15 text-emerald-500 border border-emerald-500/30'
                        : 'bg-card text-text-muted border border-border'
                    }`}
                  >
                    {item.is_shielded
                      ? item.category === 'Windows Services'
                        ? 'Disconnected'
                        : 'Cleaned & Blocked'
                      : 'Active (Stock)'}
                  </span>
                </div>
              </div>
            </div>
          ))}
        </div>
      )}
    </div>
  );
};
