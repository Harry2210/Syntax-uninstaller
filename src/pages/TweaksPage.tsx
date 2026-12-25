import React, { useCallback, useEffect, useMemo, useState } from 'react';
import { BenchResult, DebloatItem, DnsAdapter, TweakInfo } from '../types';
import { api } from '../services/api';
import {
  AlertTriangle,
  CheckCircle2,
  Gauge,
  Globe,
  Lock,
  RefreshCw,
  RotateCcw,
  Search,
  ShieldCheck,
  SlidersHorizontal,
  Zap,
} from 'lucide-react';

interface TweaksPageProps {
  onLogNotification: (title: string, message: string, level: 'info' | 'success' | 'warning' | 'error') => void;
}

type PendingAction = { mode: 'apply' | 'revert'; ids: string[] } | null;

const RISK_STYLES: Record<string, string> = {
  low: 'text-emerald-400 border-emerald-500/30 bg-emerald-500/10',
  medium: 'text-amber-400 border-amber-500/30 bg-amber-500/10',
  high: 'text-rose-400 border-rose-500/30 bg-rose-500/10',
};

// WinTune tweaks whose setting is already managed by the debloat catalog
// (telemetry covers AllowTelemetry + DiagTrack, plus advertising ID,
// feedback frequency and WerSvc). Hidden to avoid two switches per setting.
const COVERED_BY_DEBLOAT = new Set([
  'adv_id_off',
  'feedback_never',
  'svc_diagtrack',
  'telemetry_policy',
  'svc_wer',
]);

export const TweaksPage: React.FC<TweaksPageProps> = ({ onLogNotification }) => {
  const [tweaks, setTweaks] = useState<TweakInfo[]>([]);
  const [checked, setChecked] = useState<Set<string>>(new Set());
  const [search, setSearch] = useState('');
  const [busy, setBusy] = useState(false);
  const [pending, setPending] = useState<PendingAction>(null);

  const [adapters, setAdapters] = useState<DnsAdapter[]>([]);
  const [adapter, setAdapter] = useState('');
  const [hostsBlocked, setHostsBlocked] = useState(false);
  const [bench, setBench] = useState<BenchResult | null>(null);
  const [prevBench, setPrevBench] = useState<BenchResult | null>(null);
  const [benchBusy, setBenchBusy] = useState(false);
  const [debloatItems, setDebloatItems] = useState<DebloatItem[]>([]);

  const load = useCallback(async () => {
    try {
      const [res, dns, hosts, debloat] = await Promise.all([
        api.getTweaks(),
        api.getDnsAdapters(),
        api.getHostsBlockStatus(),
        api.getDebloatItems(),
      ]);
      setTweaks(res);
      setAdapters(dns);
      setHostsBlocked(hosts);
      setDebloatItems(debloat);
      setAdapter((prev) => (prev && dns.some((a) => a.name === prev) ? prev : dns[0]?.name ?? ''));
    } catch (e) {
      onLogNotification('Could not load tweaks', String(e), 'error');
    }
  }, [onLogNotification]);

  useEffect(() => {
    load();
  }, [load]);

  const filtered = useMemo(() => {
    const q = search.trim().toLowerCase();
    const base = debloatItems.length
      ? tweaks.filter((t) => !COVERED_BY_DEBLOAT.has(t.id))
      : tweaks;
    if (!q) return base;
    return base.filter((t) =>
      `${t.name} ${t.description} ${t.category}`.toLowerCase().includes(q)
    );
  }, [tweaks, search, debloatItems]);

  const grouped = useMemo(() => {
    const map = new Map<string, TweakInfo[]>();
    for (const t of filtered) {
      const list = map.get(t.category) ?? [];
      list.push(t);
      map.set(t.category, list);
    }
    return Array.from(map.entries());
  }, [filtered]);

  const toggle = (id: string) => {
    setChecked((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  };

  const runPending = async () => {
    if (!pending) return;
    const mode = pending.mode;
    setBusy(true);
    let ok = 0;
    const errors: string[] = [];
    for (const id of pending.ids) {
      const tweak = tweaks.find((t) => t.id === id);
      if (!tweak) continue;
      if (mode === 'apply' && tweak.applied) continue;
      if (mode === 'revert' && !tweak.applied) continue;
      try {
        if (mode === 'apply') await api.applyTweak(id);
        else await api.revertTweak(id);
        ok += 1;
      } catch (e) {
        errors.push(`${tweak.name}: ${e}`);
      }
    }
    await load();
    setChecked(new Set());
    setBusy(false);
    setPending(null);
    if (errors.length) {
      onLogNotification('Tweaks finished with errors', errors.join(' | '), 'error');
    } else {
      onLogNotification(
        mode === 'apply' ? 'Tweaks applied' : 'Tweaks reverted',
        `${ok} change(s) completed.`,
        'success'
      );
    }
  };

  const selAdapter = adapters.find((a) => a.name === adapter);

  const applyDns = async (primary: string, secondary: string) => {
    if (!adapter) {
      onLogNotification('DNS', 'Select an adapter first.', 'warning');
      return;
    }
    try {
      const msg = await api.setDns(adapter, primary, secondary);
      onLogNotification('DNS updated', `${adapter}: ${msg}`, 'success');
    } catch (e) {
      onLogNotification('DNS change failed', `${adapter}: ${e}`, 'error');
    }
    setAdapters(await api.getDnsAdapters());
  };

  const restoreDns = async () => {
    if (!adapter) return;
    try {
      const msg = await api.revertDns(adapter);
      onLogNotification('DNS restored', `${adapter}: ${msg}`, 'success');
    } catch (e) {
      onLogNotification('DNS restore failed', String(e), 'error');
    }
    setAdapters(await api.getDnsAdapters());
  };

  const toggleHosts = async () => {
    try {
      const msg = await api.setHostsBlock(!hostsBlocked);
      setHostsBlocked(await api.getHostsBlockStatus());
      onLogNotification('Microsoft disconnect', msg, 'success');
    } catch (e) {
      onLogNotification('Hosts change failed', String(e), 'error');
    }
  };

  const runBench = async () => {
    setBenchBusy(true);
    try {
      const res = await api.runBenchmark();
      setPrevBench(bench);
      setBench(res);
    } catch (e) {
      onLogNotification('Benchmark failed', String(e), 'error');
    } finally {
      setBenchBusy(false);
    }
  };

  const debloatGrouped = useMemo(() => {
    const map = new Map<string, DebloatItem[]>();
    for (const d of debloatItems) {
      const list = map.get(d.category) ?? [];
      list.push(d);
      map.set(d.category, list);
    }
    return Array.from(map.entries());
  }, [debloatItems]);

  const toggleDebloat = async (item: DebloatItem) => {
    try {
      await api.setDebloatItem(item.id, !item.is_shielded);
      onLogNotification(
        'Debloat',
        `${item.name}: ${item.is_shielded ? 'restored' : 'shielded'}.`,
        'success'
      );
    } catch (e) {
      onLogNotification('Debloat change failed', `${item.name}: ${e}`, 'error');
    }
    setDebloatItems(await api.getDebloatItems());
  };

  const applyRecommended = async () => {
    try {
      const n = await api.applyRecommendedDebloat();
      onLogNotification('Debloat', `${n} recommended item(s) applied.`, 'success');
    } catch (e) {
      onLogNotification('Debloat failed', String(e), 'error');
    }
    setDebloatItems(await api.getDebloatItems());
  };

  const restoreDefaults = async () => {
    try {
      const n = await api.restoreWindowsDefaults();
      onLogNotification('Debloat', `Windows defaults restored (${n} items).`, 'success');
    } catch (e) {
      onLogNotification('Restore failed', String(e), 'error');
    }
    setDebloatItems(await api.getDebloatItems());
  };

  return (
    <div className="space-y-5">
      <div className="rounded-2xl border border-border bg-gradient-to-r from-emerald-500/10 via-cyan-500/5 to-transparent p-5 flex items-start justify-between gap-4">
        <div className="flex items-start space-x-4">
          <div className="p-3 rounded-2xl bg-emerald-500/15 text-emerald-400 flex-shrink-0">
            <SlidersHorizontal className="w-6 h-6" />
          </div>
          <div>
            <h1 className="text-lg font-bold text-text-primary">Windows Tweaks Lab</h1>
            <p className="text-xs text-text-secondary mt-1 max-w-xl">
              Reversible speed, privacy and Explorer tweaks ported from WinTune. Every change is
              backed up before it is applied, and one click restores the original values.
            </p>
          </div>
        </div>
        <button
          onClick={load}
          className="px-3 py-2 rounded-xl bg-surface border border-border hover:border-primary/40 text-xs text-text-secondary flex items-center gap-2 flex-shrink-0"
        >
          <RefreshCw className="w-4 h-4" />
          Rescan
        </button>
      </div>

      <div className="rounded-2xl border border-border bg-card p-4 flex flex-wrap items-center gap-3">
        <div className="relative flex-1 min-w-[220px]">
          <Search className="w-4 h-4 absolute left-3 top-1/2 -translate-y-1/2 text-text-muted" />
          <input
            value={search}
            onChange={(e) => setSearch(e.target.value)}
            placeholder="Search tweaks..."
            className="w-full pl-9 pr-3 py-2 rounded-xl bg-surface border border-border text-xs text-text-primary outline-none focus:border-primary/50"
          />
        </div>
        <button
          onClick={() => setPending({ mode: 'apply', ids: Array.from(checked) })}
          disabled={!checked.size || busy}
          className="px-4 py-2 rounded-xl bg-emerald-600 hover:bg-emerald-500 disabled:opacity-40 text-white text-xs font-semibold flex items-center gap-2"
        >
          <Zap className="w-4 h-4" />
          Apply selected ({checked.size})
        </button>
        <button
          onClick={() => setPending({ mode: 'revert', ids: Array.from(checked) })}
          disabled={!checked.size || busy}
          className="px-4 py-2 rounded-xl bg-amber-600 hover:bg-amber-500 disabled:opacity-40 text-white text-xs font-semibold flex items-center gap-2"
        >
          <RotateCcw className="w-4 h-4" />
          Revert selected
        </button>
      </div>

      <div className="grid gap-4 lg:grid-cols-2">
        <div className="rounded-2xl border border-border bg-card p-4">
          <div className="flex items-center justify-between mb-3">
            <div className="flex items-center gap-2">
              <Gauge className="w-4 h-4 text-violet-400" />
              <span className="text-xs font-bold uppercase tracking-wider text-text-primary">
                Benchmark
              </span>
            </div>
            <button
              onClick={runBench}
              disabled={benchBusy}
              className="px-4 py-2 rounded-xl bg-violet-600 hover:bg-violet-500 disabled:opacity-40 text-white text-xs font-semibold flex items-center gap-2"
            >
              <Zap className="w-4 h-4" />
              {benchBusy ? 'Running...' : 'Run benchmark'}
            </button>
          </div>
          {bench ? (
            <div className="grid grid-cols-2 md:grid-cols-5 gap-2">
              {(
                [
                  ['CPU Mops/s', bench.cpu_mops, prevBench?.cpu_mops],
                  ['Memory MB/s', bench.mem_mb_s, prevBench?.mem_mb_s],
                  ['Disk write', bench.disk_write_mb_s, prevBench?.disk_write_mb_s],
                  ['Disk read', bench.disk_read_mb_s, prevBench?.disk_read_mb_s],
                  ['Total', bench.total, prevBench?.total],
                ] as [string, number, number | undefined][]
              ).map(([label, val, prevVal]) => (
                <div key={label} className="rounded-xl bg-surface border border-border p-3">
                  <div className="text-[10px] uppercase text-text-muted">{label}</div>
                  <div className="text-sm font-bold text-text-primary">{val.toFixed(1)}</div>
                  {typeof prevVal === 'number' && prevVal > 0 && (
                    <div
                      className={`text-[10px] font-semibold ${
                        val >= prevVal ? 'text-emerald-400' : 'text-rose-400'
                      }`}
                    >
                      {(val >= prevVal ? '+' : '') + (((val - prevVal) / prevVal) * 100).toFixed(1)}%
                      {' '}vs last
                    </div>
                  )}
                </div>
              ))}
            </div>
          ) : (
            <p className="text-[11px] text-text-muted">
              Run it once as a baseline, apply tweaks, then run again to see the difference.
            </p>
          )}
        </div>

        <div className="rounded-2xl border border-border bg-card p-4 space-y-3">
          <div className="flex items-center gap-2">
            <Globe className="w-4 h-4 text-sky-400" />
            <span className="text-xs font-bold uppercase tracking-wider text-text-primary">
              Network & Microsoft disconnect
            </span>
          </div>
          <div className="flex flex-wrap items-center gap-2">
            <select
              value={adapter}
              onChange={(e) => setAdapter(e.target.value)}
              className="px-3 py-2 rounded-xl bg-surface border border-border text-xs text-text-primary max-w-full"
            >
              {adapters.length === 0 && <option value="">No adapters found</option>}
              {adapters.map((a) => (
                <option key={a.guid} value={a.name}>
                  {a.name}
                  {a.dns ? ` - DNS: ${a.dns}` : ' - automatic DNS'}
                </option>
              ))}
            </select>
            <button onClick={() => applyDns('1.1.1.1', '1.0.0.1')} className="px-3 py-2 rounded-xl bg-orange-600/80 hover:bg-orange-500 text-white text-xs font-semibold">
              Cloudflare
            </button>
            <button onClick={() => applyDns('8.8.8.8', '8.8.4.4')} className="px-3 py-2 rounded-xl bg-sky-600/80 hover:bg-sky-500 text-white text-xs font-semibold">
              Google
            </button>
            <button onClick={() => applyDns('9.9.9.9', '149.112.112.112')} className="px-3 py-2 rounded-xl bg-violet-600/80 hover:bg-violet-500 text-white text-xs font-semibold">
              Quad9
            </button>
            <button onClick={() => applyDns('', '')} className="px-3 py-2 rounded-xl bg-surface border border-border text-xs text-text-secondary">
              Automatic
            </button>
            {selAdapter && selAdapter.saved_dns !== null && (
              <button onClick={restoreDns} className="px-3 py-2 rounded-xl bg-amber-600/80 hover:bg-amber-500 text-white text-xs font-semibold">
                Restore saved DNS
              </button>
            )}
            <button
              onClick={async () => {
                await api.flushDns();
                onLogNotification('DNS', 'Resolver cache flushed.', 'success');
              }}
              className="px-3 py-2 rounded-xl bg-surface border border-border text-xs text-text-secondary flex items-center gap-2"
            >
              <RefreshCw className="w-3.5 h-3.5" /> Flush DNS
            </button>
          </div>
          <div className="flex items-center justify-between gap-3 rounded-xl bg-surface border border-border px-3 py-2">
            <div>
              <div className="text-xs font-semibold text-text-primary">
                Block Microsoft telemetry (hosts file)
              </div>
              <div className="text-[10px] text-text-muted">
                Removable hosts-file section. Windows Update keeps working. Needs admin.
              </div>
            </div>
            <button
              onClick={toggleHosts}
              className={`px-3 py-2 rounded-xl text-white text-xs font-semibold flex-shrink-0 ${
                hostsBlocked
                  ? 'bg-amber-600 hover:bg-amber-500'
                  : 'bg-emerald-600 hover:bg-emerald-500'
              }`}
            >
              {hostsBlocked ? 'Remove block' : 'Block telemetry'}
            </button>
          </div>
        </div>
      </div>

      <div className="rounded-2xl border border-border bg-card overflow-hidden">
        <div className="px-4 py-3 border-b border-border bg-surface/50 flex flex-wrap items-center justify-between gap-2">
          <div className="flex items-center gap-2">
            <ShieldCheck className="w-4 h-4 text-cyan-400" />
            <span className="text-xs font-bold uppercase tracking-wider text-text-primary">
              Privacy & debloat
            </span>
            <span className="text-[10px] text-text-muted">(merged from the Debloatware page)</span>
          </div>
          <div className="flex gap-2">
            <button
              onClick={applyRecommended}
              className="px-3 py-1.5 rounded-lg bg-cyan-600/80 hover:bg-cyan-500 text-white text-[11px] font-semibold"
            >
              Apply recommended
            </button>
            <button
              onClick={restoreDefaults}
              className="px-3 py-1.5 rounded-lg bg-surface border border-border text-[11px] text-text-secondary"
            >
              Restore defaults
            </button>
          </div>
        </div>
        <div className="p-4 space-y-4">
          {debloatGrouped.map(([cat, items]) => (
            <div key={cat}>
              <div className="text-[10px] font-bold uppercase tracking-wider text-text-muted mb-2">
                {cat}
              </div>
              <div className="grid gap-2 md:grid-cols-2">
                {items.map((d) => (
                  <div
                    key={d.id}
                    className="flex items-center justify-between gap-3 rounded-xl border border-border bg-surface px-3 py-2"
                  >
                    <div className="min-w-0">
                      <div className="text-xs font-semibold text-text-primary truncate">
                        {d.name}
                      </div>
                      <div className="text-[10px] text-text-muted truncate">
                        {d.description}
                      </div>
                    </div>
                    <div className="flex items-center gap-1.5 flex-shrink-0">
                      <button
                        type="button"
                        role="switch"
                        aria-checked={d.is_shielded}
                        title={
                          d.is_shielded
                            ? 'Protected - click to restore the Windows default'
                            : 'Windows default - click to protect'
                        }
                        onClick={() => toggleDebloat(d)}
                        className={`relative w-10 h-5 rounded-full transition-colors ${
                          d.is_shielded ? 'bg-cyan-500' : 'bg-gray-500/60'
                        }`}
                      >
                        <span
                          className={`absolute top-0.5 left-0.5 w-4 h-4 rounded-full bg-white shadow transition-transform ${
                            d.is_shielded ? 'translate-x-5' : ''
                          }`}
                        />
                      </button>
                      <span
                        className={`text-[10px] font-semibold w-6 ${
                          d.is_shielded ? 'text-cyan-400' : 'text-text-muted'
                        }`}
                      >
                        {d.is_shielded ? 'On' : 'Off'}
                      </span>
                    </div>
                  </div>
                ))}
              </div>
            </div>
          ))}
          {debloatItems.length === 0 && (
            <div className="text-[11px] text-text-muted">No debloat catalog available.</div>
          )}
        </div>
      </div>

      {debloatItems.length > 0 && (
        <p className="text-[10px] text-text-muted px-1 -mt-1">
          Settings already covered by the debloat section above are hidden from the tweak list to
          avoid duplicates.
        </p>
      )}

      {grouped.map(([category, items]) => (
        <div key={category} className="rounded-2xl border border-border bg-card overflow-hidden">
          <div className="px-4 py-3 border-b border-border bg-surface/50 flex items-center gap-2">
            <Gauge className="w-4 h-4 text-primary" />
            <span className="text-xs font-bold uppercase tracking-wider text-text-primary">
              {category}
            </span>
            <span className="text-[10px] text-text-muted">{items.length}</span>
          </div>
          <div className="divide-y divide-border">
            {items.map((t) => (
              <label
                key={t.id}
                className="flex items-start gap-3 px-4 py-3 hover:bg-surface/40 cursor-pointer"
              >
                <input
                  type="checkbox"
                  checked={checked.has(t.id)}
                  onChange={() => toggle(t.id)}
                  className="mt-1 accent-emerald-500"
                />
                <div className="flex-1 min-w-0">
                  <div className="flex items-center flex-wrap gap-2">
                    <span className="text-xs font-semibold text-text-primary">{t.name}</span>
                    <span
                      className={`text-[9px] font-bold uppercase px-1.5 py-0.5 rounded border ${
                        RISK_STYLES[t.risk] ?? RISK_STYLES.low
                      }`}
                    >
                      {t.risk}
                    </span>
                    {t.admin && (
                      <span className="text-[9px] text-amber-400 flex items-center gap-1">
                        <Lock className="w-3 h-3" /> admin
                      </span>
                    )}
                    {t.applied && (
                      <span className="text-[9px] text-emerald-400 flex items-center gap-1">
                        <CheckCircle2 className="w-3 h-3" /> applied
                      </span>
                    )}
                  </div>
                  <p className="text-[11px] text-text-secondary mt-1">{t.description}</p>
                  <p className="text-[10px] text-text-muted mt-0.5">Scope: {t.scope}</p>
                </div>
              </label>
            ))}
          </div>
        </div>
      ))}

      {grouped.length === 0 && (
        <div className="text-center text-xs text-text-muted py-10">
          No tweaks match your search.
        </div>
      )}

      {pending && (
        <div
          className="fixed inset-0 z-50 bg-black/60 flex items-center justify-center p-6"
          onClick={() => !busy && setPending(null)}
        >
          <div
            className="w-full max-w-md rounded-2xl border border-border bg-card p-5 space-y-3"
            onClick={(e) => e.stopPropagation()}
          >
            <div className="flex items-center gap-2 text-text-primary font-bold text-sm">
              <AlertTriangle className="w-4 h-4 text-amber-400" />
              {pending.mode === 'apply' ? 'Apply selected tweaks?' : 'Revert selected tweaks?'}
            </div>
            <p className="text-xs text-text-secondary">
              {pending.mode === 'apply'
                ? `${pending.ids.length} tweak(s) will be applied. A backup of the original values is saved first.`
                : `${pending.ids.length} tweak(s) will be restored from backup.`}
            </p>
            <div className="flex justify-end gap-2 pt-1">
              <button
                disabled={busy}
                onClick={() => setPending(null)}
                className="px-4 py-2 rounded-xl bg-surface border border-border text-xs text-text-secondary"
              >
                Cancel
              </button>
              <button
                disabled={busy}
                onClick={runPending}
                className={`px-4 py-2 rounded-xl text-white text-xs font-semibold ${
                  pending.mode === 'apply'
                    ? 'bg-emerald-600 hover:bg-emerald-500'
                    : 'bg-amber-600 hover:bg-amber-500'
                }`}
              >
                {busy ? 'Working...' : 'Confirm'}
              </button>
            </div>
          </div>
        </div>
      )}
    </div>
  );
};
