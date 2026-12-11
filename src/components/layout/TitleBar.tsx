import React from 'react';
import { Minus, X, Sparkles } from 'lucide-react';
import { api } from '../../services/api';
import { AppUpdateManifest } from '../../services/appUpdater';

interface TitleBarProps {
  availableUpdate?: AppUpdateManifest | null;
  onOpenUpdateModal?: () => void;
}

export const TitleBar: React.FC<TitleBarProps> = ({ availableUpdate, onOpenUpdateModal }) => {
  const handleMinimize = async (e: React.MouseEvent) => {
    e.stopPropagation();
    try {
      await api.windowMinimize();
    } catch (err) {
      console.error('Minimize error:', err);
    }
  };

  const handleClose = async (e: React.MouseEvent) => {
    e.stopPropagation();
    try {
      await api.windowClose();
    } catch (err) {
      console.error('Close error:', err);
    }
  };

  return (
    <header
      className="h-9 w-full bg-background border-b border-border flex items-center justify-between select-none z-50 flex-shrink-0"
    >
      {/* Left App Logo & Title (Draggable) */}
      <div
        data-tauri-drag-region
        className="flex items-center space-x-2.5 h-full px-3.5 cursor-default flex-shrink-0"
      >
        <img
          src="/logo.png"
          alt="Syntax Uninstaller"
          className="w-5 h-5 object-contain pointer-events-none select-none drop-shadow-[0_1px_4px_rgba(124,92,252,0.4)]"
        />
        <span className="text-xs font-semibold text-text-primary tracking-wide font-sans pointer-events-none">
          Syntax Uninstaller
        </span>

        {/* Update Available Badge */}
        {availableUpdate && onOpenUpdateModal && (
          <button
            type="button"
            onClick={onOpenUpdateModal}
            className="flex items-center space-x-1.5 px-2.5 py-0.5 rounded-full bg-emerald-500/20 text-emerald-300 border border-emerald-500/40 text-[10px] font-bold shadow-[0_0_12px_rgba(16,185,129,0.3)] hover:bg-emerald-500/30 transition-all cursor-pointer animate-pulse pointer-events-auto ml-1"
          >
            <Sparkles className="w-3 h-3 text-emerald-400" />
            <span>Update Available (v{availableUpdate.version})</span>
          </button>
        )}
      </div>

      {/* Middle Draggable Space */}
      <div
        data-tauri-drag-region
        className="flex-1 h-full cursor-default"
      />

      {/* Right Window Controls (Fixed size window: Minimize and Close only) */}
      <div className="flex items-center h-full flex-shrink-0 pointer-events-auto">
        <button
          type="button"
          onClick={handleMinimize}
          className="w-11 h-full flex items-center justify-center text-text-muted hover:text-text-primary hover:bg-surface active:bg-surface-elevated transition-colors cursor-pointer"
          title="Minimize"
          aria-label="Minimize"
        >
          <Minus className="w-3.5 h-3.5 stroke-[1.5]" />
        </button>

        <button
          type="button"
          onClick={handleClose}
          className="w-12 h-full flex items-center justify-center text-text-muted hover:text-white hover:bg-[#E81123] active:bg-[#C90E1D] transition-colors cursor-pointer"
          title="Close"
          aria-label="Close"
        >
          <X className="w-4 h-4 stroke-[1.5]" />
        </button>
      </div>
    </header>
  );
};
