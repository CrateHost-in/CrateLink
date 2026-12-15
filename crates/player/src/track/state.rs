//! Track end reasons.

/// Why a track stopped playing on an [`AudioPlayer`](crate::AudioPlayer).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioTrackEndReason {
    /// Track reached its natural end.
    Finished,
    /// Track failed to load or decode.
    LoadFailed,
    /// Track was explicitly stopped.
    Stopped,
    /// Track was replaced by another track.
    Replaced,
    /// Track was cleaned up because no consumer pulled frames.
    Cleanup,
    /// Track crossfaded into a successor.
    Crossfade,
    /// Track handed off gaplessly to a successor.
    Gapless,
}

impl AudioTrackEndReason {
    /// Whether clients should start the next queued track.
    pub fn may_start_next(self) -> bool {
        matches!(self, Self::Finished | Self::LoadFailed)
    }
}
