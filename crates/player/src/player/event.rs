//! Player lifecycle events and listener trait.

use crate::error::FriendlyException;
use crate::track::state::AudioTrackEndReason;
use crate::track::AudioTrackInfo;

/// Events emitted by an [`AudioPlayer`](super::AudioPlayer) to registered listeners.
#[derive(Debug, Clone)]
pub enum AudioEvent {
    /// A track started playing.
    TrackStart(AudioTrackInfo),
    /// A track ended with the given reason.
    TrackEnd(AudioTrackInfo, AudioTrackEndReason),
    /// A track encountered an error during loading or decoding.
    TrackException(AudioTrackInfo, FriendlyException),
    /// A track stalled for longer than `track_stuck_threshold_ms`.
    TrackStuck(AudioTrackInfo, u64),
    /// A crossfaded or gapless successor became the active track.
    TrackPromoted(AudioTrackInfo),
    /// Player was paused.
    PlayerPause,
    /// Player was resumed.
    PlayerResume,
}

/// Listener for [`AudioEvent`]s emitted by an [`AudioPlayer`](super::AudioPlayer).
pub trait AudioEventListener: Send + Sync {
    /// Handle an emitted [`AudioEvent`].
    fn on_event(&self, event: &AudioEvent);
}
