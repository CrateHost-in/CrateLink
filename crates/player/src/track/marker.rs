//! Position markers attached to an active track.

use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_MARKER_ID: AtomicU64 = AtomicU64::new(1);

/// Opaque identifier for a registered [`TrackMarker`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct MarkerId(u64);

/// Reason a [`TrackMarkerHandler`] was invoked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarkerState {
    /// Playback reached the marker's timecode naturally.
    Reached,
    /// Marker was installed at or behind the current playback position.
    Late,
    /// Track was stopped before reaching the marker.
    Stopped,
    /// Track ended before reaching the marker.
    Ended,
    /// Marker was explicitly removed via `remove_marker`.
    Removed,
    /// Playback seeked past the marker's timecode.
    Bypassed,
    /// Marker was overwritten by another marker or track.
    Overwritten,
}

/// Callback invoked once when a [`TrackMarker`] triggers or is cancelled.
pub type TrackMarkerHandler = Box<dyn FnOnce(MarkerState) + Send + Sync>;

/// A position trigger attached to a playing track.
pub struct TrackMarker {
    id: MarkerId,
    /// Trigger position in milliseconds.
    pub position_ms: u64,
    handler: Option<TrackMarkerHandler>,
}

impl TrackMarker {
    /// Create a new [`TrackMarker`] at `position_ms`.
    pub fn new(position_ms: u64, handler: TrackMarkerHandler) -> Self {
        Self {
            id: MarkerId(NEXT_MARKER_ID.fetch_add(1, Ordering::Relaxed)),
            position_ms,
            handler: Some(handler),
        }
    }

    /// The unique [`MarkerId`] for this marker.
    pub fn id(&self) -> MarkerId {
        self.id
    }

    /// Invoke the handler with `state` if it has not been invoked yet.
    pub fn fire(&mut self, state: MarkerState) {
        if let Some(handler) = self.handler.take() {
            handler(state);
        }
    }
}
