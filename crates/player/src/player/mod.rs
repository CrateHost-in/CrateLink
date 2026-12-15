//! `AudioPlayer`, `AudioPlayerManager`, decode thread pool, and Symphonia + Opus pipeline.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use bytes::Bytes;
use symphonia::core::codecs::audio::AudioDecoderOptions;
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, SeekMode, SeekTo};
use symphonia::core::io::{MediaSourceStream, MediaSourceStreamOptions};
use symphonia::core::meta::MetadataOptions;
use symphonia::core::units::Time;

use crate::config::{AudioConfiguration, CrossfadeOptions, TapeOptions};
use crate::dsp::{
    audio_buffer_to_interleaved_f32, resample_interleaved, CHANNELS,
    OPUS_FRAME_SAMPLES_INTERLEAVED, OPUS_FRAME_SAMPLES_PER_CH, TARGET_SAMPLE_RATE,
};
use crate::error::{FriendlyException, Result};
use crate::filter::config::FilterConfig;
use crate::filter::FilterChain;
use crate::frame::AudioFrame;
use crate::search::{AudioSearchResult, SearchType};
use crate::source::{decode_track_base64, encode_track_base64, AudioSourceManager, DecodedTrackInfo};
use crate::track::marker::{MarkerId, MarkerState, TrackMarker};
use crate::track::state::AudioTrackEndReason;
use crate::track::{AudioTrack, AudioTrackInfo, LoadResult, TrackStream};

pub mod event;

use event::{AudioEvent, AudioEventListener};

static LIVE_DECODE_THREADS: AtomicUsize = AtomicUsize::new(0);

/// Number of currently running audio decode threads.
pub fn live_decode_threads() -> usize {
    LIVE_DECODE_THREADS.load(Ordering::Relaxed)
}

/// Manages source managers, track loading/encoding, and creating [`AudioPlayer`] instances.
#[derive(Clone)]
pub struct AudioPlayerManager {
    inner: Arc<ManagerInner>,
}

struct ManagerInner {
    config: RwLock<AudioConfiguration>,
    frame_buffer_duration_ms: AtomicU64,
    use_seek_ghosting: AtomicBool,
    sources: RwLock<Vec<Arc<dyn AudioSourceManager>>>,
    loader_running: AtomicUsize,
    loader_timed_out: AtomicU64,
}

impl Default for AudioPlayerManager {
    fn default() -> Self {
        Self::new()
    }
}

impl AudioPlayerManager {
    /// Create a new [`AudioPlayerManager`] with default configuration.
    pub fn new() -> Self {
        Self {
            inner: Arc::new(ManagerInner {
                config: RwLock::new(AudioConfiguration::default()),
                frame_buffer_duration_ms: AtomicU64::new(5_000),
                use_seek_ghosting: AtomicBool::new(true),
                sources: RwLock::new(Vec::new()),
                loader_running: AtomicUsize::new(0),
                loader_timed_out: AtomicU64::new(0),
            }),
        }
    }

    /// Update the engine-wide [`AudioConfiguration`].
    pub fn set_configuration(&self, config: AudioConfiguration) {
        *self.inner.config.write().unwrap_or_else(|e| e.into_inner()) = config;
    }

    /// Set the per-player frame buffer duration in milliseconds.
    pub fn set_frame_buffer_duration(&self, duration_ms: u64) {
        self.inner
            .frame_buffer_duration_ms
            .store(duration_ms.max(200), Ordering::Relaxed);
    }

    /// Configure seek ghosting (kept for compatibility).
    pub fn set_use_seek_ghosting(&self, use_seek_ghosting: bool) {
        self.inner
            .use_seek_ghosting
            .store(use_seek_ghosting, Ordering::Relaxed);
    }

    /// Register an [`AudioSourceManager`] in priority order.
    pub fn register_source_manager(&self, source: Arc<dyn AudioSourceManager>) {
        self.inner
            .sources
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .push(source);
    }

    /// Create a new [`AudioPlayer`] bound to this manager's configuration.
    pub fn create_player(&self) -> AudioPlayer {
        AudioPlayer::new(Arc::clone(&self.inner))
    }

    /// Number of currently running track-load calls.
    pub fn loader_running(&self) -> usize {
        self.inner.loader_running.load(Ordering::Relaxed)
    }

    /// Number of track-load calls that timed out.
    pub fn loader_timed_out(&self) -> u64 {
        self.inner.loader_timed_out.load(Ordering::Relaxed)
    }

    /// Resolve `identifier` using registered source managers.
    pub async fn load_item(&self, identifier: String) -> LoadResult {
        self.inner.loader_running.fetch_add(1, Ordering::Relaxed);
        let sources = self
            .inner
            .sources
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone();

        let mut result = LoadResult::NoMatches;
        for src in sources {
            match src.load_item(&identifier).await {
                LoadResult::NoMatches => continue,
                other => {
                    result = other;
                    break;
                }
            }
        }
        self.inner.loader_running.fetch_sub(1, Ordering::Relaxed);
        result
    }

    /// Perform a categorized search across registered source managers.
    pub async fn load_search(&self, query: String, types: Vec<SearchType>) -> AudioSearchResult {
        let sources = self
            .inner
            .sources
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone();

        for src in sources {
            if let Some(res) = src.load_search(&query, &types).await {
                return res;
            }
        }
        AudioSearchResult::default()
    }

    /// Encode `track` to Lavalink v4 base64 format.
    pub fn encode_track(&self, track: &dyn AudioTrack) -> Result<String> {
        let sources = self
            .inner
            .sources
            .read()
            .unwrap_or_else(|e| e.into_inner());
        let src = sources
            .iter()
            .find(|s| s.source_name() == track.source_name())
            .map(|s| s.as_ref());
        encode_track_base64(track, src)
    }

    /// Decode a base64 track using the matching registered source manager, or `Ok(None)` if not registered.
    pub fn decode_track(&self, encoded: &str) -> Result<Option<Box<dyn AudioTrack>>> {
        let decoded = decode_track_base64(encoded)?;
        let sources = self
            .inner
            .sources
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        for src in sources {
            if src.source_name() == decoded.source_name {
                if let Some(track) = src.decode_track(decoded.info.clone(), &decoded.detail)? {
                    return Ok(Some(track));
                }
            }
        }
        Ok(None)
    }

    /// Decode metadata only from a base64 track.
    pub fn decode_track_info(&self, encoded: &str) -> Result<DecodedTrackInfo> {
        decode_track_base64(encoded)
    }
}

/// Per-player options (filters).
pub struct AudioPlayerOptions {
    filters: Mutex<FilterConfig>,
    filter_gen: AtomicU64,
}

impl AudioPlayerOptions {
    fn new() -> Self {
        Self {
            filters: Mutex::new(FilterConfig::default()),
            filter_gen: AtomicU64::new(0),
        }
    }

    /// Replace the active filter configuration.
    pub fn set_filters(&self, config: FilterConfig) {
        *self.filters.lock().unwrap_or_else(|e| e.into_inner()) = config;
        self.filter_gen.fetch_add(1, Ordering::Release);
    }

    fn snapshot(&self) -> (u64, FilterConfig) {
        let gen = self.filter_gen.load(Ordering::Acquire);
        let cfg = self
            .filters
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        (gen, cfg)
    }
}

enum DecodeCommand {
    Seek(u64),
    Stop,
}

struct ActivePlayback {
    info: AudioTrackInfo,
    seekable: bool,
    cmd_tx: std::sync::mpsc::Sender<DecodeCommand>,
    frames: Arc<Mutex<VecDeque<AudioFrame>>>,
    position_ms: Arc<AtomicU64>,
    ended: Arc<AtomicBool>,
}

struct PendingNext {
    info: AudioTrackInfo,
    options: CrossfadeOptions,
    frames: Arc<Mutex<VecDeque<AudioFrame>>>,
    cmd_tx: std::sync::mpsc::Sender<DecodeCommand>,
    position_ms: Arc<AtomicU64>,
    ended: Arc<AtomicBool>,
    promoted: bool,
}

/// Guild-level audio player that decodes, filters, encodes to Opus, and serves 20 ms frames.
pub struct AudioPlayer {
    manager: Arc<ManagerInner>,
    options: AudioPlayerOptions,
    listeners: Mutex<Vec<Arc<dyn AudioEventListener>>>,
    paused: AtomicBool,
    volume: AtomicI32,
    tape: Mutex<Option<TapeOptions>>,
    active: Mutex<Option<ActivePlayback>>,
    pending_next: Mutex<Option<PendingNext>>,
    markers: Mutex<Vec<TrackMarker>>,
    last_provide_at: Mutex<Option<Instant>>,
}

impl AudioPlayer {
    fn new(manager: Arc<ManagerInner>) -> Self {
        Self {
            manager,
            options: AudioPlayerOptions::new(),
            listeners: Mutex::new(Vec::new()),
            paused: AtomicBool::new(false),
            volume: AtomicI32::new(100),
            tape: Mutex::new(None),
            active: Mutex::new(None),
            pending_next: Mutex::new(None),
            markers: Mutex::new(Vec::new()),
            last_provide_at: Mutex::new(None),
        }
    }

    /// Access per-player options (such as filters).
    pub fn options(&self) -> &AudioPlayerOptions {
        &self.options
    }

    /// Register an [`AudioEventListener`].
    pub fn add_listener(&self, listener: Arc<dyn AudioEventListener>) {
        self.listeners
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(listener);
    }

    fn emit(&self, event: AudioEvent) {
        let listeners = self
            .listeners
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        for listener in listeners {
            listener.on_event(&event);
        }
    }

    /// Returns `true` if playback is paused.
    pub fn is_paused(&self) -> bool {
        self.paused.load(Ordering::Acquire)
    }

    /// Pause or resume playback.
    pub fn set_paused(&self, paused: bool) {
        let prev = self.paused.swap(paused, Ordering::AcqRel);
        if prev != paused {
            self.emit(if paused {
                AudioEvent::PlayerPause
            } else {
                AudioEvent::PlayerResume
            });
        }
    }

    /// Current volume (`0..=1000`, default `100`).
    pub fn volume(&self) -> i32 {
        self.volume.load(Ordering::Acquire)
    }

    /// Set player volume (`0..=1000`).
    pub fn set_volume(&self, volume: i32) {
        self.volume.store(volume.clamp(0, 1000), Ordering::Release);
    }

    /// Set tape slow-down/spin-up options.
    pub fn set_tape(&self, options: Option<TapeOptions>) {
        *self.tape.lock().unwrap_or_else(|e| e.into_inner()) = options;
    }

    /// Current playback position in milliseconds, or `None` if idle.
    pub fn position(&self) -> Option<u64> {
        let active = self.active.lock().unwrap_or_else(|e| e.into_inner());
        active
            .as_ref()
            .map(|a| a.position_ms.load(Ordering::Acquire))
    }

    /// Whether the currently playing track supports seeking.
    pub fn is_seekable(&self) -> bool {
        let active = self.active.lock().unwrap_or_else(|e| e.into_inner());
        active.as_ref().is_some_and(|a| a.seekable)
    }

    /// Metadata of the currently playing track, if any.
    pub fn playing_track(&self) -> Option<AudioTrackInfo> {
        let active = self.active.lock().unwrap_or_else(|e| e.into_inner());
        active.as_ref().map(|a| a.info.clone())
    }

    /// Seek the current track to `position_ms`. No-op if idle or non-seekable.
    pub fn set_position(&self, position_ms: u64) {
        let cmd_tx = {
            let active = self.active.lock().unwrap_or_else(|e| e.into_inner());
            let Some(ref a) = *active else {
                return;
            };
            if !a.seekable {
                return;
            }
            a.position_ms.store(position_ms, Ordering::Release);
            a.cmd_tx.clone()
        };
        let _ = cmd_tx.send(DecodeCommand::Seek(position_ms));
        self.evaluate_markers(position_ms, true);
    }

    /// Start playing `track` from `position_ms`, replacing any current track.
    pub fn play_track_at(self: &Arc<Self>, track: Box<dyn AudioTrack>, position_ms: u64) {
        self.stop_internal(AudioTrackEndReason::Replaced);
        self.paused.store(false, Ordering::Release);
        *self.last_provide_at.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());

        let info = track.info().clone();
        let seekable = !info.is_stream;
        let frames = Arc::new(Mutex::new(VecDeque::with_capacity(256)));
        let position = Arc::new(AtomicU64::new(position_ms));
        let ended = Arc::new(AtomicBool::new(false));
        let (cmd_tx, cmd_rx) = std::sync::mpsc::channel();

        {
            let mut active = self.active.lock().unwrap_or_else(|e| e.into_inner());
            *active = Some(ActivePlayback {
                info: info.clone(),
                seekable,
                cmd_tx,
                frames: Arc::clone(&frames),
                position_ms: Arc::clone(&position),
                ended: Arc::clone(&ended),
            });
        }

        self.emit(AudioEvent::TrackStart(info.clone()));

        let player_weak = Arc::downgrade(self);
        let manager = Arc::clone(&self.manager);
        let frames_clone = Arc::clone(&frames);
        let pos_clone = Arc::clone(&position);
        let ended_clone = Arc::clone(&ended);

        std::thread::Builder::new()
            .name(format!("cratelink-decode-{}", info.identifier))
            .spawn(move || {
                LIVE_DECODE_THREADS.fetch_add(1, Ordering::Relaxed);
                run_decode_loop(
                    player_weak,
                    manager,
                    track,
                    position_ms,
                    frames_clone,
                    pos_clone,
                    ended_clone,
                    cmd_rx,
                    false,
                );
                LIVE_DECODE_THREADS.fetch_sub(1, Ordering::Relaxed);
            })
            .ok();
    }

    /// Stop the current track (and any pending transition) with `Stopped`.
    pub fn stop_track(&self) {
        self.stop_internal(AudioTrackEndReason::Stopped);
    }

    fn stop_internal(&self, reason: AudioTrackEndReason) {
        self.clear_pending_next(reason);
        self.fire_all_markers(MarkerState::Stopped);

        let prev = self.active.lock().unwrap_or_else(|e| e.into_inner()).take();
        *self.last_provide_at.lock().unwrap_or_else(|e| e.into_inner()) = None;
        if let Some(a) = prev {
            a.ended.store(true, Ordering::Release);
            let _ = a.cmd_tx.send(DecodeCommand::Stop);
            self.emit(AudioEvent::TrackEnd(a.info, reason));
        }
    }

    /// Register a position [`TrackMarker`], returning its [`MarkerId`].
    pub fn add_marker(&self, mut marker: TrackMarker) -> Option<MarkerId> {
        let cur_pos = self.position();
        if let Some(pos) = cur_pos {
            if pos >= marker.position_ms {
                marker.fire(MarkerState::Late);
                return None;
            }
        }
        let id = marker.id();
        self.markers
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(marker);
        Some(id)
    }

    /// Remove a previously registered [`TrackMarker`] by [`MarkerId`].
    pub fn remove_marker(&self, id: MarkerId) {
        let mut markers = self.markers.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(pos) = markers.iter().position(|m| m.id() == id) {
            let mut m = markers.remove(pos);
            drop(markers);
            m.fire(MarkerState::Removed);
        }
    }

    fn evaluate_markers(&self, pos_ms: u64, is_seek: bool) {
        let mut to_fire = Vec::new();
        {
            let mut markers = self.markers.lock().unwrap_or_else(|e| e.into_inner());
            let mut i = 0;
            while i < markers.len() {
                if pos_ms >= markers[i].position_ms {
                    to_fire.push(markers.remove(i));
                } else {
                    i += 1;
                }
            }
        }
        let state = if is_seek {
            MarkerState::Bypassed
        } else {
            MarkerState::Reached
        };
        for mut m in to_fire {
            m.fire(state);
        }
    }

    fn fire_all_markers(&self, state: MarkerState) {
        let markers: Vec<TrackMarker> = {
            let mut guard = self.markers.lock().unwrap_or_else(|e| e.into_inner());
            std::mem::take(&mut *guard)
        };
        for mut m in markers {
            m.fire(state);
        }
    }

    /// End the current track with [`AudioTrackEndReason::Cleanup`] if no consumer pulled a frame
    /// within `threshold_ms`.
    pub fn check_cleanup(&self, threshold_ms: u64) {
        let should_cleanup = {
            let active = self.active.lock().unwrap_or_else(|e| e.into_inner());
            if active.is_none() {
                return;
            }
            let last = self
                .last_provide_at
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            last.is_some_and(|t| t.elapsed().as_millis() as u64 >= threshold_ms)
        };
        if should_cleanup {
            self.stop_internal(AudioTrackEndReason::Cleanup);
        }
    }

    /// Returns `true` if a crossfade or gapless successor is currently prepared.
    pub fn has_pending_next(&self) -> bool {
        self.pending_next
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_some()
    }

    /// Pre-buffer `track` as a crossfade or gapless successor.
    pub fn prepare_next(
        self: &Arc<Self>,
        track: Box<dyn AudioTrack>,
        options: CrossfadeOptions,
        position_ms: u64,
    ) -> bool {
        if self.active.lock().unwrap_or_else(|e| e.into_inner()).is_none() {
            return false;
        }
        self.clear_pending_next(AudioTrackEndReason::Replaced);

        let info = track.info().clone();
        let frames = Arc::new(Mutex::new(VecDeque::with_capacity(256)));
        let position = Arc::new(AtomicU64::new(position_ms));
        let ended = Arc::new(AtomicBool::new(false));
        let (cmd_tx, cmd_rx) = std::sync::mpsc::channel();

        {
            let mut pending = self.pending_next.lock().unwrap_or_else(|e| e.into_inner());
            *pending = Some(PendingNext {
                info: info.clone(),
                options,
                frames: Arc::clone(&frames),
                cmd_tx,
                position_ms: Arc::clone(&position),
                ended: Arc::clone(&ended),
                promoted: false,
            });
        }

        self.emit(AudioEvent::TrackStart(info.clone()));

        let player_weak = Arc::downgrade(self);
        let manager = Arc::clone(&self.manager);
        std::thread::Builder::new()
            .name(format!("cratelink-next-{}", info.identifier))
            .spawn(move || {
                LIVE_DECODE_THREADS.fetch_add(1, Ordering::Relaxed);
                run_decode_loop(
                    player_weak,
                    manager,
                    track,
                    position_ms,
                    frames,
                    position,
                    ended,
                    cmd_rx,
                    true,
                );
                LIVE_DECODE_THREADS.fetch_sub(1, Ordering::Relaxed);
            })
            .ok();

        true
    }

    /// Promote the prepared successor to the active track immediately.
    pub fn promote_pending_now(&self) -> bool {
        let Some(pending) = self
            .pending_next
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
        else {
            return false;
        };

        let end_reason = if pending.options.is_gapless() {
            AudioTrackEndReason::Gapless
        } else {
            AudioTrackEndReason::Crossfade
        };

        self.fire_all_markers(MarkerState::Ended);
        let outgoing = self.active.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(a) = outgoing {
            a.ended.store(true, Ordering::Release);
            let _ = a.cmd_tx.send(DecodeCommand::Stop);
            self.emit(AudioEvent::TrackEnd(a.info, end_reason));
        }

        let info = pending.info.clone();
        {
            let mut active = self.active.lock().unwrap_or_else(|e| e.into_inner());
            *active = Some(ActivePlayback {
                info: info.clone(),
                seekable: !info.is_stream,
                cmd_tx: pending.cmd_tx,
                frames: pending.frames,
                position_ms: pending.position_ms,
                ended: pending.ended,
            });
        }
        self.emit(AudioEvent::TrackPromoted(info));
        true
    }

    fn clear_pending_next(&self, reason: AudioTrackEndReason) {
        if let Some(p) = self
            .pending_next
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
        {
            p.ended.store(true, Ordering::Release);
            let _ = p.cmd_tx.send(DecodeCommand::Stop);
            if !p.promoted {
                self.emit(AudioEvent::TrackEnd(p.info, reason));
            }
        }
    }

    /// Pull the next 20 ms Opus [`AudioFrame`] for the voice send loop, or `None` if paused/empty.
    pub fn try_provide(&self) -> Option<AudioFrame> {
        *self.last_provide_at.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
        if self.paused.load(Ordering::Acquire) {
            return None;
        }

        let (frame, pos_ms, finished_active) = {
            let mut active_guard = self.active.lock().unwrap_or_else(|e| e.into_inner());
            let Some(ref active) = *active_guard else {
                return None;
            };
            let frame = active
                .frames
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .pop_front();
            if let Some(ref f) = frame {
                active.position_ms.store(f.timecode, Ordering::Release);
                (Some(f.clone()), Some(f.timecode), None)
            } else if active.ended.load(Ordering::Acquire) {
                let ended = active_guard.take();
                (None, None, ended)
            } else {
                (None, None, None)
            }
        };

        if let Some(ms) = pos_ms {
            self.evaluate_markers(ms, false);
        }

        if let Some(ended) = finished_active {
            if self.has_pending_next() {
                // Re-insert briefly or promote directly:
                self.fire_all_markers(MarkerState::Ended);
                let pending = self
                    .pending_next
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .take();
                if let Some(p) = pending {
                    let reason = if p.options.is_gapless() {
                        AudioTrackEndReason::Gapless
                    } else {
                        AudioTrackEndReason::Crossfade
                    };
                    self.emit(AudioEvent::TrackEnd(ended.info, reason));
                    let info = p.info.clone();
                    *self.active.lock().unwrap_or_else(|e| e.into_inner()) =
                        Some(ActivePlayback {
                            info: info.clone(),
                            seekable: !info.is_stream,
                            cmd_tx: p.cmd_tx,
                            frames: p.frames,
                            position_ms: p.position_ms,
                            ended: p.ended,
                        });
                    self.emit(AudioEvent::TrackPromoted(info));
                    return self.try_provide();
                }
            } else {
                self.fire_all_markers(MarkerState::Ended);
                self.emit(AudioEvent::TrackEnd(ended.info, AudioTrackEndReason::Finished));
            }
        }

        frame
    }
}

#[allow(clippy::too_many_arguments)]
fn run_decode_loop(
    player_weak: std::sync::Weak<AudioPlayer>,
    manager: Arc<ManagerInner>,
    track: Box<dyn AudioTrack>,
    start_ms: u64,
    frames_out: Arc<Mutex<VecDeque<AudioFrame>>>,
    position_ms: Arc<AtomicU64>,
    ended: Arc<AtomicBool>,
    cmd_rx: std::sync::mpsc::Receiver<DecodeCommand>,
    is_pending: bool,
) {
    let info = track.info().clone();
    let stream_res = if start_ms > 0 {
        track.open_stream_at(start_ms)
    } else {
        track.open_stream()
    };

    let TrackStream {
        source,
        mime_type,
        seek_by_restart,
    } = match stream_res {
        Ok(s) => s,
        Err(err) => {
            if let Some(p) = player_weak.upgrade() {
                p.emit(AudioEvent::TrackException(info, err));
            }
            ended.store(true, Ordering::Release);
            return;
        }
    };

    let mut hint = Hint::new();
    if let Some(ref mime) = mime_type {
        if mime.contains('/') {
            hint.mime_type(mime);
        } else {
            hint.with_extension(mime);
        }
    }

    let mss = MediaSourceStream::new(source, MediaSourceStreamOptions::default());
    let mut format = match symphonia::default::get_probe().probe(
        &hint,
        mss,
        FormatOptions::default(),
        MetadataOptions::default(),
    ) {
        Ok(p) => p,
        Err(err) => {
            if let Some(p) = player_weak.upgrade() {
                p.emit(
                    AudioEvent::TrackException(
                        info,
                        FriendlyException::suspicious("Failed to probe audio stream")
                            .with_cause(err.to_string()),
                    ),
                );
            }
            ended.store(true, Ordering::Release);
            return;
        }
    };

    let Some(audio_track) = format
        .tracks()
        .iter()
        .find(|t| t.codec_params.as_ref().is_some_and(|p| p.is_audio()))
    else {
        if let Some(p) = player_weak.upgrade() {
            p.emit(AudioEvent::TrackException(
                info,
                FriendlyException::common("No playable audio track in stream"),
            ));
        }
        ended.store(true, Ordering::Release);
        return;
    };

    let track_id = audio_track.id;
    let audio_params = audio_track
        .codec_params
        .as_ref()
        .and_then(|p| p.audio())
        .expect("checked is_audio")
        .clone();
    let mut decoder = match symphonia::default::get_codecs()
        .make_audio_decoder(&audio_params, &AudioDecoderOptions::default())
    {
        Ok(d) => d,
        Err(err) => {
            if let Some(p) = player_weak.upgrade() {
                p.emit(
                    AudioEvent::TrackException(
                        info,
                        FriendlyException::fault("Unsupported audio codec")
                            .with_cause(err.to_string()),
                    ),
                );
            }
            ended.store(true, Ordering::Release);
            return;
        }
    };

    let cfg = manager
        .config
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    let mut encoder = match opus_rs::OpusEncoder::new(
        TARGET_SAMPLE_RATE as i32,
        CHANNELS,
        opus_rs::Application::Audio,
    ) {
        Ok(mut enc) => {
            enc.bitrate_bps = cfg.opus_bitrate;
            enc.complexity = cfg.opus_encoding_quality as i32;
            enc
        }
        Err(err) => {
            if let Some(p) = player_weak.upgrade() {
                p.emit(
                    AudioEvent::TrackException(
                        info,
                        FriendlyException::fault("Failed to initialize Opus encoder")
                            .with_cause(err.to_string()),
                    ),
                );
            }
            ended.store(true, Ordering::Release);
            return;
        }
    };

    if start_ms > 0 && !seek_by_restart {
        if let Some(time) = Time::try_from_secs_f64(start_ms as f64 / 1000.0) {
            let _ = format.seek(
                SeekMode::Accurate,
                SeekTo::Time {
                    time,
                    track_id: Some(track_id),
                },
            );
        }
    }

    // Pre-allocated, reused scratch buffers for zero-allocation 20ms hot loop.
    let mut pcm_scratch: Vec<f32> = Vec::with_capacity(8192);
    let mut resampled_scratch: Vec<f32> = Vec::with_capacity(8192);
    let mut pcm_ring: VecDeque<f32> = VecDeque::with_capacity(OPUS_FRAME_SAMPLES_INTERLEAVED * 4);
    let mut frame_pcm: [f32; OPUS_FRAME_SAMPLES_INTERLEAVED] =
        [0.0; OPUS_FRAME_SAMPLES_INTERLEAVED];
    let mut opus_out: [u8; 4000] = [0u8; 4000];

    let mut filter_chain = FilterChain::new();
    let mut last_filter_gen = u64::MAX;
    let mut current_ms = start_ms;

    let max_buffered_frames =
        (manager.frame_buffer_duration_ms.load(Ordering::Relaxed) / 20).max(10) as usize;

    loop {
        while let Ok(cmd) = cmd_rx.try_recv() {
            match cmd {
                DecodeCommand::Stop => {
                    ended.store(true, Ordering::Release);
                    return;
                }
                DecodeCommand::Seek(ms) => {
                    if let Some(time) = Time::try_from_secs_f64(ms as f64 / 1000.0) {
                        let _ = format.seek(
                            SeekMode::Accurate,
                            SeekTo::Time {
                                time,
                                track_id: Some(track_id),
                            },
                        );
                    }
                    decoder.reset();
                    pcm_ring.clear();
                    frames_out.lock().unwrap_or_else(|e| e.into_inner()).clear();
                    current_ms = ms;
                    position_ms.store(ms, Ordering::Release);
                }
            }
        }

        if ended.load(Ordering::Acquire) {
            return;
        }

        // Backpressure when the 20ms frame buffer is full.
        {
            let q = frames_out.lock().unwrap_or_else(|e| e.into_inner());
            if q.len() >= max_buffered_frames {
                drop(q);
                std::thread::sleep(Duration::from_millis(10));
                continue;
            }
        }

        let Some(player) = player_weak.upgrade() else {
            ended.store(true, Ordering::Release);
            return;
        };

        let (fgen, fcfg) = player.options.snapshot();
        if fgen != last_filter_gen {
            filter_chain.set_config(fcfg);
            last_filter_gen = fgen;
        }
        let vol = player.volume();
        let vol_scale = (vol as f32) / 100.0;
        let speed = filter_chain.timescale_speed();
        let quality = cfg.resampling_quality;

        let packet = match format.next_packet() {
            Ok(Some(pkt)) => pkt,
            Ok(None) => break,
            Err(SymphoniaError::IoError(ref io_err))
                if io_err.kind() == std::io::ErrorKind::UnexpectedEof =>
            {
                break;
            }
            Err(SymphoniaError::ResetRequired) => {
                decoder.reset();
                continue;
            }
            Err(_) => break,
        };

        if packet.track_id != track_id {
            continue;
        }

        let decoded = match decoder.decode(&packet) {
            Ok(d) => d,
            Err(SymphoniaError::DecodeError(_)) => continue,
            Err(_) => break,
        };

        let src_rate = audio_buffer_to_interleaved_f32(&decoded, &mut pcm_scratch);
        resample_interleaved(
            &pcm_scratch,
            src_rate,
            speed,
            quality,
            &mut resampled_scratch,
        );

        // Identity-filter fast-path bypass: only run DSP when filters are active.
        if !filter_chain.is_identity() {
            filter_chain.process_interleaved(&mut resampled_scratch);
        }

        if (vol_scale - 1.0).abs() > 1e-4 {
            for s in &mut resampled_scratch {
                *s = (*s * vol_scale).clamp(-1.0, 1.0);
            }
        }

        pcm_ring.extend(resampled_scratch.iter().copied());

        while pcm_ring.len() >= OPUS_FRAME_SAMPLES_INTERLEAVED {
            for slot in &mut frame_pcm {
                *slot = pcm_ring.pop_front().unwrap_or(0.0);
            }
            if let Ok(len) = encoder.encode(&frame_pcm, OPUS_FRAME_SAMPLES_PER_CH, &mut opus_out) {
                let frame = AudioFrame::new(
                    Bytes::copy_from_slice(&opus_out[..len]),
                    current_ms,
                    vol,
                );
                frames_out
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .push_back(frame);
                current_ms += 20;
            }
        }

        if is_pending {
            // Yield gently while pre-buffering.
            std::thread::yield_now();
        }
    }

    // Pad any trailing partial frame with silence.
    if !pcm_ring.is_empty() {
        frame_pcm.fill(0.0);
        for (i, s) in pcm_ring.drain(..).enumerate() {
            if i < OPUS_FRAME_SAMPLES_INTERLEAVED {
                frame_pcm[i] = s;
            }
        }
        if let Ok(len) = encoder.encode(&frame_pcm, OPUS_FRAME_SAMPLES_PER_CH, &mut opus_out) {
            let vol = player_weak
                .upgrade()
                .map(|p| p.volume())
                .unwrap_or(100);
            frames_out
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push_back(AudioFrame::new(
                    Bytes::copy_from_slice(&opus_out[..len]),
                    current_ms,
                    vol,
                ));
        }
    }

    ended.store(true, Ordering::Release);
}
