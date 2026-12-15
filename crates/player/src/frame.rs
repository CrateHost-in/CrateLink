//! Encoded 20 ms Opus audio frame.

use bytes::Bytes;

/// A single 20 ms Opus frame ready to send to Discord voice.
#[derive(Debug, Clone)]
pub struct AudioFrame {
    /// Opus-encoded frame bytes.
    pub data: Bytes,
    /// Track playback position in milliseconds at the start of this frame.
    pub timecode: u64,
    /// Effective volume when this frame was produced.
    pub volume: i32,
}

impl AudioFrame {
    /// Create a new [`AudioFrame`].
    pub fn new(data: Bytes, timecode: u64, volume: i32) -> Self {
        Self {
            data,
            timecode,
            volume,
        }
    }
}
