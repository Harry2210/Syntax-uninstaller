import React from 'react';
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
} from 'lucide-react';

interface SidebarProps {
  currentPage: PageId;
  onSelectPage: (page: PageId) => void;
  unreadNotificationsCount?: number;
}

interface NavItem {
  id: PageId;
  label: string;
  desc: string;
  icon: React.ComponentType<{ className?: string }>;
  iconColor: string;
  activeBg: string;
  activeBorder: string;
  activeGlow: string;
}

const NAV_ITEMS: NavItem[] = [
  {
    id: 'all-programs',
    label: 'Uninstall Apps',
    desc: 'Remove programs without leftovers',
    icon: Layers,
    iconColor: 'text-[#A78BFA]',
    activeBg: 'bg-gradient-to-r from-violet-600/35 to-purple-600/25',
    activeBorder: 'border-violet-500/50',
    activeGlow: 'shadow-[0_0_20px_rgba(139,92,246,0.25)]',
  },
  {
    id: 'junk-cleaner',
    label: 'Clean Junk Files',
    desc: 'Free up disk space safely',
    icon: Trash2,
    iconColor: 'text-[#22D3EE]',
    activeBg: 'bg-gradient-to-r from-cyan-600/35 to-teal-600/25',
    activeBorder: 'border-cyan-500/50',
    activeGlow: 'shadow-[0_0_20px_rgba(6,182,212,0.25)]',
  },
  {
    id: 'startup-manager',
    label: 'Speed Up PC',
    desc: 'Make Windows start faster',
    icon: Cpu,
    iconColor: 'text-[#FBBF24]',
    activeBg: 'bg-gradient-to-r from-amber-600/35 to-orange-600/25',
    activeBorder: 'border-amber-500/50',
    activeGlow: 'shadow-[0_0_20px_rgba(245,158,11,0.25)]',
  },
  {
    id: 'tweaks',
    label: 'Tweak Windows',
    desc: 'Reversible speed & privacy tweaks',
    icon: SlidersHorizontal,
    iconColor: 'text-emerald-400',
    activeBg: 'bg-gradient-to-r from-emerald-600/35 to-teal-600/25',
    activeBorder: 'border-emerald-500/50',
    activeGlow: 'shadow-[0_0_20px_rgba(16,185,129,0.25)]',
  },
  {
    id: 'software-updater',
    label: 'Update Software',
    desc: 'Patch outdated apps',
    icon: DownloadCloud,
    iconColor: 'text-[#38BDF8]',
    activeBg: 'bg-gradient-to-r from-sky-600/35 to-blue-600/25',
    activeBorder: 'border-sky-500/50',
    activeGlow: 'shadow-[0_0_20px_rgba(56,189,248,0.25)]',
  },
  {
    id: 'toolbox',
    label: 'Tools & Recovery',
    desc: 'Orphans, forced removal, backups',
    icon: ShieldAlert,
    iconColor: 'text-rose-400',
    activeBg: 'bg-rose-600/20',
    activeBorder: 'border-rose-500/40',
    activeGlow: '',
  },
];

export const Sidebar: React.FC<SidebarProps> = ({
  currentPage,
  onSelectPage,
}) => {
  return (
    <aside className="w-56 h-full bg-sidebar border-r border-border flex flex-col justify-between select-none flex-shrink-0 p-3 py-4 z-20">
      {/* Everyday Care Navigation Links */}
      <div className="space-y-1.5">
        {NAV_ITEMS.map((item) => {
          const Icon = item.icon;
          const isActive = currentPage === item.id;

          return (
            <button
              key={item.id}
              onClick={() => onSelectPage(item.id)}
              className={`w-full text-left px-3 py-2.5 rounded-xl flex items-center justify-between transition-colors border ${
                isActive
                  ? 'bg-primary/15 border-primary/40 text-text-primary'
                  : 'bg-transparent border-transparent hover:bg-surface text-text-secondary hover:text-text-primary'
              }`}
            >
              <div className="flex items-center space-x-2.5 min-w-0">
                <Icon className={`w-4 h-4 flex-shrink-0 ${item.iconColor}`} />
                <div className="min-w-0">
                  <div className={`text-xs font-semibold truncate leading-tight ${isActive ? 'text-primary' : 'text-text-primary'}`}>
                    {item.label}
                  </div>
                  <div className="text-[10px] text-text-muted truncate mt-0.5 leading-tight">
                    {item.desc}
                  </div>
                </div>
              </div>
            </button>
          );
        })}
      </div>

      {/* Bottom Utility Actions */}
      <div className="pt-3 border-t border-border space-y-1">
        <div className="grid grid-cols-2 gap-1.5">
          <button
            onClick={() => onSelectPage('settings')}
            className={`flex items-center space-x-2 px-3 py-2 rounded-xl text-xs font-medium transition-colors ${
              currentPage === 'settings'
                ? 'bg-primary/15 text-primary font-semibold'
                : 'text-text-muted hover:text-text-primary hover:bg-surface'
            }`}
          >
            <Settings className="w-3.5 h-3.5" />
            <span className="truncate">Settings</span>
          </button>

          <button
            onClick={() => onSelectPage('about')}
            className={`flex items-center space-x-2 px-3 py-2 rounded-xl text-xs font-medium transition-colors ${
              currentPage === 'about'
                ? 'bg-primary/15 text-primary font-semibold'
                : 'text-text-muted hover:text-text-primary hover:bg-surface'
            }`}
          >
            <Info className="w-3.5 h-3.5" />
            <span className="truncate">About</span>
          </button>
        </div>
      </div>
    </aside>
  );
};
