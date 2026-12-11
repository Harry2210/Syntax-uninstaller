import React, { useEffect, useState } from 'react';
import { BackupRecord } from '../types';
import { api } from '../services/api';
import { History, ShieldCheck, Download, RotateCcw, Trash2, Plus, Clock, FileCode } from 'lucide-react';
import { StatusBadge } from '../components/common/StatusBadge';
import { ConfirmationDialog } from '../components/common/ConfirmationDialog';

interface BackupManagerPageProps {
  onLogNotification: (title: string, message: string, level: 'info' | 'success' | 'warning' | 'error') => void;
}

export const BackupManagerPage: React.FC<BackupManagerPageProps> = ({ onLogNotification }) => {
  const [backups, setBackups] = useState<BackupRecord[]>([]);
  const [confirmRestore, setConfirmRestore] = useState<BackupRecord | null>(null);

  const loadBackups = async () => {
    try {
      const list = await api.listBackups();
      setBackups(list);
    } catch {
      setBackups([]);
    }
  };

  useEffect(() => {
    loadBackups();
  }, []);

  const handleRestore = async (bkp: BackupRecord) => {
    setConfirmRestore(null);
    try {
      await api.restoreRegistryBackup(bkp.file_path);
      onLogNotification('Restore Completed', `Successfully restored backup: ${bkp.target_name}`, 'success');
    } catch (e: any) {
      onLogNotification('Restore Error', String(e), 'error');
    }
  };

  const handleDeleteBackup = async (bkp: BackupRecord) => {
    try {
      await api.deleteBackup(bkp.file_path);
      setBackups((prev) => prev.filter((item) => item.id !== bkp.id));
      onLogNotification('Backup Deleted', `Removed backup file ${bkp.target_name}.`, 'info');
    } catch (e: any) {
      onLogNotification('Delete Error', String(e), 'error');
    }
  };

  const handleCreateRestorePoint = async () => {
    try {
      const msg = await api.createRestorePoint('Syntax Uninstaller Manual Checkpoint');
      onLogNotification('System Restore Point Created', msg, 'success');
      loadBackups();
    } catch (e: any) {
      onLogNotification('Restore Point Error', String(e), 'error');
    }
  };

  return (
    <div className="space-y-6 pb-12 animate-fade-in max-w-5xl">
      <div className="p-5 bg-card border border-border rounded-2xl flex flex-col sm:flex-row items-center justify-between gap-4">
        <div className="flex items-center space-x-3.5">
          <div className="p-3 bg-secondary/15 text-secondary rounded-2xl">
            <History className="w-6 h-6" />
          </div>
          <div>
            <h3 className="text-sm font-bold text-text-primary">Backup & Recovery Center</h3>
            <p className="text-xs text-text-muted mt-0.5">
              Review automatically archived Registry snapshots, configuration backups, and Windows System Restore points.
            </p>
          </div>
        </div>

        <button
          onClick={handleCreateRestorePoint}
          className="flex items-center space-x-2 px-4 py-2.5 bg-primary hover:bg-primary-hover text-white text-xs font-bold rounded-xl shadow-lg shadow-primary/20 transition-all"
        >
          <Plus className="w-4 h-4" />
          <span>Create System Restore Point</span>
        </button>
      </div>

      {/* Backups List */}
      <div className="bg-card border border-border rounded-2xl overflow-hidden divide-y divide-border">
        {backups.length === 0 ? (
          <div className="p-8 text-center text-xs text-text-muted">
            No saved registry backups found yet. Registry snapshots exported from Registry Utilities or Forced Uninstall appear here.
          </div>
        ) : (
          backups.map((bkp) => (
            <div
              key={bkp.id}
              className="p-4 flex flex-col sm:flex-row sm:items-center justify-between gap-3 hover:bg-surface/50 transition-colors text-xs"
            >
              <div className="min-w-0 space-y-0.5">
                <div className="flex items-center space-x-2">
                  <span className="font-bold text-text-primary truncate">{bkp.target_name}</span>
                  <StatusBadge status={bkp.backup_type} variant="info" />
                </div>
                <p className="text-[11px] text-text-muted font-mono truncate max-w-lg">
                  {bkp.file_path}
                </p>
                <p className="text-[10px] text-text-secondary">
                  {new Date(bkp.created_at).toLocaleString()} • {(bkp.size_bytes / 1024).toFixed(0)} KB • {bkp.notes}
                </p>
              </div>

              <div className="flex items-center space-x-2 self-end sm:self-center">
                <button
                  onClick={() => setConfirmRestore(bkp)}
                  className="flex items-center space-x-1 px-3 py-1.5 bg-secondary/15 hover:bg-secondary/25 text-secondary border border-secondary/30 rounded-xl text-xs font-semibold transition-colors"
                >
                  <RotateCcw className="w-3.5 h-3.5" />
                  <span>Restore</span>
                </button>
                <button
                  onClick={() => handleDeleteBackup(bkp)}
                  className="p-1.5 bg-danger/10 hover:bg-danger/20 text-danger border border-danger/25 rounded-xl transition-colors"
                  title="Delete backup file"
                >
                  <Trash2 className="w-3.5 h-3.5" />
                </button>
              </div>
            </div>
          ))
        )}
      </div>

      {confirmRestore && (
        <ConfirmationDialog
          isOpen={true}
          title={`Restore ${confirmRestore.target_name}`}
          message={`Are you sure you want to restore this ${confirmRestore.backup_type} backup? This will rewrite the registry entries back into Windows.`}
          confirmText="Confirm Restoration"
          cancelText="Cancel"
          onConfirm={() => handleRestore(confirmRestore)}
          onCancel={() => setConfirmRestore(null)}
        />
      )}
    </div>
  );
};
