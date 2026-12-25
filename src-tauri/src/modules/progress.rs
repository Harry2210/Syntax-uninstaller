use serde::Serialize;
use std::sync::atomic::{AtomicU32, Ordering};
use tauri::Emitter;

/// A single progress event emitted during long-running operations.
#[derive(Debug, Clone, Serialize)]
pub struct ProgressEvent {
    pub operation: String,
    pub stage: String,
    pub percent: u32,
    pub message: String,
    pub detail: Option<String>,
}

/// Emits progress events to the Tauri frontend.
/// `app` must be the `tauri::AppHandle` so events can reach the WebView.
pub fn emit_progress(
    app: &tauri::AppHandle,
    operation: &str,
    stage: &str,
    percent: u32,
    message: impl Into<String>,
) {
    let _ = app.emit("operation-progress", ProgressEvent {
        operation: operation.to_string(),
        stage: stage.to_string(),
        percent: percent.clamp(0, 100),
        message: message.into(),
        detail: None,
    });
}

/// Emits a progress event with optional detail string.
pub fn emit_progress_detail(
    app: &tauri::AppHandle,
    operation: &str,
    stage: &str,
    percent: u32,
    message: impl Into<String>,
    detail: impl Into<String>,
) {
    let _ = app.emit("operation-progress", ProgressEvent {
        operation: operation.to_string(),
        stage: stage.to_string(),
        percent: percent.clamp(0, 100),
        message: message.into(),
        detail: Some(detail.into()),
    });
}

/// A simple atomic counter for tracking progress across threads.
#[derive(Default)]
pub struct ProgressCounter {
    current: AtomicU32,
    total: AtomicU32,
}

impl ProgressCounter {
    pub fn new(total: u32) -> Self {
        Self {
            current: AtomicU32::new(0),
            total: AtomicU32::new(total),
        }
    }

    pub fn increment(&self) -> u32 {
        let current = self.current.fetch_add(1, Ordering::Relaxed) + 1;
        let total = self.total.load(Ordering::Relaxed);
        if total > 0 {
            (current * 100) / total
        } else {
            0
        }
    }

    pub fn percent(&self) -> u32 {
        let current = self.current.load(Ordering::Relaxed);
        let total = self.total.load(Ordering::Relaxed);
        if total > 0 {
            (current * 100) / total
        } else {
            0
        }
    }
}