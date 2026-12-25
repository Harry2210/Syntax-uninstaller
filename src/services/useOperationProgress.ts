import { useCallback, useEffect, useRef, useState } from 'react';
import { api } from './api';

export interface OperationProgressEvent {
  stage: string;
  percent: number;
  message: string;
  result?: any;
}

export interface UseOperationProgressReturn {
  events: OperationProgressEvent[];
  currentStage: string;
  currentPercent: number;
  currentMessage: string;
  isComplete: boolean;
  hasError: boolean;
  result: any | null;
  startListening: () => void;
  stopListening: () => void;
  clear: () => void;
}

/**
 * Hook that listens to Tauri `operation-progress` events from the backend.
 * Provides a clean reactive interface for tracking long-running operations.
 */
export function useOperationProgress(): UseOperationProgressReturn {
  const [events, setEvents] = useState<OperationProgressEvent[]>([]);
  const unlistenRef = useRef<(() => void) | null>(null);
  const isListeningRef = useRef(false);

  const startListening = useCallback(() => {
    if (isListeningRef.current) return;
    unlistenRef.current = api.onUninstallProgress((event) => {
      setEvents((prev) => [...prev, event]);
    });
    isListeningRef.current = true;
  }, []);

  const stopListening = useCallback(() => {
    if (unlistenRef.current) {
      unlistenRef.current();
      unlistenRef.current = null;
    }
    isListeningRef.current = false;
  }, []);

  const clear = useCallback(() => {
    setEvents([]);
  }, []);

  useEffect(() => {
    return () => {
      stopListening();
    };
  }, [stopListening]);

  const lastEvent = events[events.length - 1];
  const isComplete =
    events.length > 0 &&
    (lastEvent.stage === 'completed' || lastEvent.stage === 'force_completed');
  const hasError =
    events.length > 0 &&
    (lastEvent.stage.includes('error') || lastEvent.stage.includes('failed'));

  return {
    events,
    currentStage: lastEvent?.stage || 'idle',
    currentPercent: lastEvent?.percent || 0,
    currentMessage: lastEvent?.message || '',
    isComplete,
    hasError,
    result: lastEvent?.result || null,
    startListening,
    stopListening,
    clear,
  };
}