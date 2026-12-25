import React, { useState } from 'react';
import { PageId } from '../../types';
import {
  Layers,
  Trash2,
  Cpu,
  DownloadCloud,
  ShieldAlert,
  Settings,
  Info,
  Power,
  SlidersHorizontal,
  Zap,
  Crosshair,
  Activity,
  Sparkles,
  Compass,
  FileSpreadsheet,
  EyeOff,
  Flame,
  PlaySquare,
  MousePointerClick,
  Clock,
  History,
  Unlock,
  ChevronDown,
  ChevronUp,
} from 'lucide-react';

interface SidebarProps {
  currentPage: PageId;
  onSelectPage: (page: PageId) => void;
  unreadNotificationsCount?: number;
}

interface NavCategory {
  id: string;
  label: string;
  desc: string;
  icon: React.ComponentType<{ className?: string }>;
  iconColor: string;
  pages: Array<{
    id: PageId;
    label: string;
    desc: string;
    icon: React.ComponentType<{ className?: string }>;
    iconColor: string;
  }>;
}

const NAV_CATEGORIES: NavCategory[] = [
  {
    id: 'uninstaller',
    label: 'App Uninstaller',
    desc: 'Complete removal without leftovers',
    icon: Layers,
    iconColor: 'text-[#A78BFA]',
    pages: [
      { id: 'all-programs', label: 'Installed Apps', desc: 'Remove desktop programs cleanly', icon: Layers, iconColor: 'text-[#A78BFA]' },
      { id: 'forced-uninstall', label: 'Stuck Apps', desc: 'Force-remove broken uninstallers', icon: ShieldAlert, iconColor: 'text-[#EF4444]' },
      { id: 'hunter-mode', label: 'Hunter Mode', desc: 'Target running processes for removal', icon: Crosshair, iconColor: 'text-[#8B5CF6]' },
      { id: 'installation-monitor', label: 'Install Monitor', desc: 'Track what installers change', icon: Activity, iconColor: 'text-[#22D3EE]' },
    ],
  },
  {
    id: 'cleanup',
    label: 'Clean & Privacy',
    desc: 'Purge junk files and traces',
    icon: Trash2,
    iconColor: 'text-[#22D3EE]',
    pages: [
      { id: 'junk-cleaner', label: 'Junk Files', desc: 'Temporary files and caches', icon: Trash2, iconColor: 'text-[#22D3EE]' },
      { id: 'windows-cleaner', label: 'Windows Privacy', desc: 'Recent history and telemetry', icon: Sparkles, iconColor: 'text-[#22D3EE]' },
      { id: 'browser-cleaner', label: 'Browser Cache', desc: 'Web browsing traces', icon: Compass, iconColor: 'text-[#22D3EE]' },
      { id: 'office-cleaner', label: 'Office Clutter', desc: 'Office document cache', icon: FileSpreadsheet, iconColor: 'text-[#22D3EE]' },
      { id: 'evidence-remover', label: 'Evidence Remover', desc: 'Deleted-file wiper', icon: EyeOff, iconColor: 'text-[#22D3EE]' },
      { id: 'secure-delete', label: 'File Shredder', desc: 'Permanent file destruction', icon: Flame, iconColor: 'text-[#22D3EE]' },
    ],
  },
  {
    id: 'management',
    label: 'System Optimization',
    desc: 'Boot speed, services, processes',
    icon: Cpu,
    iconColor: 'text-[#FBBF24]',
    pages: [
      { id: 'startup-manager', label: 'Startup Programs', desc: 'Control boot-time apps', icon: PlaySquare, iconColor: 'text-[#FBBF24]' },
      { id: 'software-updater', label: 'Software Updater', desc: 'Keep apps current', icon: DownloadCloud, iconColor: 'text-[#FBBF24]' },
      { id: 'context-menu', label: 'Right-Click Menu', desc: 'Shell extension manager', icon: MousePointerClick, iconColor: 'text-[#FBBF24]' },
      { id: 'process-manager', label: 'Running Apps', desc: 'Live process monitor', icon: Cpu, iconColor: 'text-[#FBBF24]' },
      { id: 'services-manager', label: 'Windows Services', desc: 'Service start-type control', icon: SlidersHorizontal, iconColor: 'text-[#FBBF24]' },
      { id: 'scheduled-tasks', label: 'Scheduled Tasks', desc: 'Automated task manager', icon: Clock, iconColor: 'text-[#FBBF24]' },
    ],
  },
  {
    id: 'tools',
    label: 'Tools & Recovery',
    desc: 'File unlocker, backups, diagnostics',
    icon: ShieldAlert,
    iconColor: 'text-rose-400',
    pages: [
      { id: 'file-unlocker', label: 'Locked Files', desc: 'Unlock and delete locked files', icon: Unlock, iconColor: 'text-rose-400' },
      { id: 'backup-manager', label: 'Backup & Restore', desc: 'Registry and system backups', icon: History, iconColor: 'text-rose-400' },
      { id: 'system-info', label: 'PC Specs', desc: 'Hardware information', icon: Info, iconColor: 'text-rose-400' },
    ],
  },
];

export const Sidebar: React.FC<SidebarProps> = ({
  currentPage,
  onSelectPage,
}) => {
  const [expandedCategories, setExpandedCategories] = useState<Set<string>>(new Set(['uninstaller']));

  const toggleCategory = (catId: string) => {
    setExpandedCategories((prev) => {
      const next = new Set(prev);
      if (next.has(catId)) {
        next.delete(catId);
      } else {
        next.add(catId);
      }
      return next;
    });
  };

  const isExpanded = (catId: string) => expandedCategories.has(catId);

  return (
    <aside className="w-56 h-full bg-sidebar border-r border-border flex flex-col select-none flex-shrink-0 p-3 py-4 z-20 overflow-y-auto">
      {NAV_CATEGORIES.map((cat) => {
        const catIcon = cat.icon;
        const catPages = cat.pages;
        const hasActive = catPages.some((p) => currentPage === p.id);
        const expanded = isExpanded(cat.id);

        const CatIcon = cat.icon;
        const ChevronIcon = expanded ? ChevronUp : ChevronDown;

        return (
          <div key={cat.id} className="mb-3">
            {/* Category Header - Clickable to toggle */}
            <button
              onClick={() => toggleCategory(cat.id)}
              className="w-full flex items-center space-x-2 px-2 py-2 text-xs font-semibold text-text-muted uppercase tracking-wider transition-colors hover:text-text-primary hover:bg-surface/30 rounded-lg"
            >
              <CatIcon className={`w-3 h-3 ${cat.iconColor}`} />
              <span className="flex-1">{cat.label}</span>
              <ChevronIcon className={`w-3 h-3 ${cat.iconColor}`} />
            </button>

            {/* Pages in Category - Only show when expanded */}
            {expanded && (
              <div className="space-y-0.5 ml-2 mt-1">
                {catPages.map((page) => {
                  const Icon = page.icon;
                  const isActive = currentPage === page.id;
                  return (
                    <button
                      key={page.id}
                      onClick={() => onSelectPage(page.id)}
                      className={`w-full text-left px-3 py-2 rounded-lg flex items-center space-x-2 transition-colors border ${
                        isActive
                          ? 'bg-gradient-to-r from-primary/15 to-secondary/15 border-primary/40 text-primary'
                          : 'bg-transparent border-transparent hover:bg-surface/50 text-text-secondary hover:text-text-primary'
                      }`}
                    >
                      <Icon className={`w-3.5 h-3.5 flex-shrink-0 ${page.iconColor}`} />
                      <div className="min-w-0 flex-1">
                        <div className={`text-xs font-medium truncate ${isActive ? 'text-primary' : 'text-text-primary'}`}>
                          {page.label}
                        </div>
                        <div className="text-[9px] text-text-muted truncate mt-0.5">
                          {page.desc}
                        </div>
                      </div>
                    </button>
                  );
                })}
              </div>
            )}
          </div>
        );
      })}

      <div className="mt-auto pt-4 border-t border-border space-y-1">
        <div className="grid grid-cols-2 gap-1">
          <button
            onClick={() => onSelectPage('settings')}
            className={`w-full flex items-center space-x-2 px-3 py-2 rounded-lg text-xs font-medium transition-colors ${
              currentPage === 'settings'
                ? 'bg-primary/15 text-primary border-primary/40'
                : 'bg-transparent border-transparent hover:bg-surface text-text-secondary hover:text-text-primary'
            }`}
          >
            <Settings className="w-3 h-3" />
            <span className="truncate">Settings</span>
          </button>
          <button
            onClick={() => onSelectPage('about')}
            className={`w-full flex items-center space-x-2 px-3 py-2 rounded-lg text-xs font-medium transition-colors ${
              currentPage === 'about'
                ? 'bg-primary/15 text-primary border-primary/40'
                : 'bg-transparent border-transparent hover:bg-surface text-text-secondary hover:text-text-primary'
            }`}
          >
            <Info className="w-3 h-3" />
            <span className="truncate">About</span>
          </button>
        </div>
      </div>
    </aside>
  );
};