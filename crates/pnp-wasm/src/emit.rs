//! Thread-safe progress queue and runtime-to-frontend event mapping.
//!
//! Per-layer module dispatch fans out across rayon workers. On `wasm32` those
//! workers are web workers that must never touch JS closures from the main
//! thread's realm, so [`QueueEmitter`] records every runtime [`ProgressEvent`]
//! behind a mutex. The transport adapter drains the queue on the JS thread
//! once the runtime call returns (or at a main-thread flush point) and forwards
//! each mapped [`FrontendEvent`] to the JS callback in order.

use std::sync::Mutex;

use slicer_frontend::{FrontendEvent, FrontendEventPayload};
use slicer_runtime::progress_events::{ProgressEvent, ProgressEventType, ProgressPhase};
use slicer_runtime::ProgressEventEmitter;

/// Collects runtime progress events from any thread for later main-thread
/// delivery.
#[derive(Default)]
pub struct QueueEmitter {
    events: Mutex<Vec<ProgressEvent>>,
}

impl QueueEmitter {
    /// Create an empty queue.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Take every queued event in emission order.
    #[must_use]
    pub fn drain(&self) -> Vec<ProgressEvent> {
        std::mem::take(&mut *self.events.lock().expect("progress queue poisoned"))
    }
}

impl ProgressEventEmitter for QueueEmitter {
    fn emit(&self, event: ProgressEvent) {
        self.events
            .lock()
            .expect("progress queue poisoned")
            .push(event);
    }
}

fn phase_name(phase: Option<ProgressPhase>) -> &'static str {
    match phase {
        Some(ProgressPhase::Validation) => "validation",
        Some(ProgressPhase::Prepass) => "prepass",
        Some(ProgressPhase::PerLayer) => "per_layer",
        Some(ProgressPhase::Postpass) => "postpass",
        None => "slice",
    }
}

fn progress_event(event: &ProgressEvent, message: Option<String>) -> FrontendEvent {
    FrontendEvent::new(FrontendEventPayload::Progress {
        phase: phase_name(event.phase).to_owned(),
        layer: event.layer_index,
        total_layers: None,
        fraction: None,
        message,
    })
}

/// Map one runtime progress event onto the versioned frontend event contract.
///
/// Lifecycle framing (`started`/`completed`) is owned by `slicer-frontend`, so
/// slice-level terminal events return `None`.
#[must_use]
pub fn progress_event_to_frontend(event: ProgressEvent) -> Option<FrontendEvent> {
    match event.event {
        ProgressEventType::PhaseStart => Some(progress_event(
            &event,
            Some(format!("{} phase started", phase_name(event.phase))),
        )),
        ProgressEventType::PhaseComplete => Some(progress_event(
            &event,
            Some(format!("{} phase completed", phase_name(event.phase))),
        )),
        ProgressEventType::LayerStart | ProgressEventType::LayerComplete => {
            Some(progress_event(&event, None))
        }
        ProgressEventType::StageStart | ProgressEventType::StageComplete => None,
        ProgressEventType::ModuleStart => {
            Some(FrontendEvent::new(FrontendEventPayload::ModuleStarted {
                module_id: event.module_id.unwrap_or_default(),
                stage: event.stage.unwrap_or_default(),
                layer: event.layer_index,
            }))
        }
        ProgressEventType::ModuleComplete => {
            Some(FrontendEvent::new(FrontendEventPayload::ModuleCompleted {
                module_id: event.module_id.unwrap_or_default(),
                stage: event.stage.unwrap_or_default(),
                layer: event.layer_index,
                duration_ms: event.elapsed_ms,
            }))
        }
        ProgressEventType::ModuleLog => Some(FrontendEvent::new(FrontendEventPayload::Log {
            level: event.level.unwrap_or_else(|| "info".to_owned()),
            message: event.message.unwrap_or_default(),
            module_id: event.module_id,
        })),
        ProgressEventType::ModuleError | ProgressEventType::ValidationError => {
            let error = event.error?;
            if error.fatal {
                Some(FrontendEvent::new(FrontendEventPayload::Error {
                    code: Some(error.code.to_string()),
                    message: error.message,
                }))
            } else {
                Some(FrontendEvent::new(FrontendEventPayload::Warning {
                    message: error.message,
                }))
            }
        }
        ProgressEventType::Cancelled => Some(FrontendEvent::new(FrontendEventPayload::Cancelled {
            message: event
                .message
                .unwrap_or_else(|| "slice cancelled".to_owned()),
        })),
        ProgressEventType::SliceWarning => {
            let warning = event.warning?;
            Some(FrontendEvent::new(FrontendEventPayload::Warning {
                message: format!("{} ({})", warning.msg, warning.params.join(", ")),
            }))
        }
        ProgressEventType::SliceComplete
        | ProgressEventType::SliceStats
        | ProgressEventType::ProfileSummary => None,
    }
}
