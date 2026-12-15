use std::sync::{Arc, RwLock};

use bytes::Bytes;

/// Current lifecycle state of a [`VoiceConnection`](crate::VoiceConnection).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ConnectionState {
    /// Not connected to a Discord voice server.
    Disconnected,
    /// Performing the WebSocket + UDP handshake.
    Connecting,
    /// Connected and actively ready to send/receive audio.
    Connected,
    /// Attempting to resume or reconnect after a transient gateway interruption.
    Reconnecting,
}

/// Connection parameters obtained from Discord's `VOICE_STATE_UPDATE` and `VOICE_SERVER_UPDATE`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VoiceServerInfo {
    /// Target Discord guild ID.
    pub guild_id: u64,
    /// Bot user ID.
    pub user_id: u64,
    /// Target voice channel ID (`0` if unknown).
    pub channel_id: u64,
    /// Voice session ID from `VOICE_STATE_UPDATE`.
    pub session_id: String,
    /// Voice connection token from `VOICE_SERVER_UPDATE`.
    pub token: String,
    /// Voice server endpoint (host or `host:port`, with or without `wss://`).
    pub endpoint: String,
}

/// Events emitted by a [`VoiceConnection`](crate::VoiceConnection) to registered listeners.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VoiceEvent {
    /// The voice gateway handshake succeeded and UDP audio transport is ready.
    GatewayReady {
        ssrc: u32,
        ip: String,
        port: u16,
    },
    /// The voice gateway WebSocket closed.
    GatewayClosed {
        code: u16,
        reason: String,
        by_remote: bool,
    },
    /// The voice gateway resumed an existing session.
    GatewayResumed,
    /// The connection transitioned to a new [`ConnectionState`].
    StateChanged(ConnectionState),
    /// A remote user's speaking state changed on the voice gateway.
    Speaking {
        user_id: u64,
        ssrc: u32,
        speaking: u32,
    },
}

/// Listener notified of [`VoiceEvent`]s emitted by a voice connection.
pub trait VoiceEventListener: Send + Sync {
    /// Handle a voice lifecycle event.
    fn on_event(&self, event: &VoiceEvent);
}

/// Thread-safe registry that fans out [`VoiceEvent`]s to [`VoiceEventListener`]s.
#[derive(Clone, Default)]
pub struct EventDispatcher {
    listeners: Arc<RwLock<Vec<Arc<dyn VoiceEventListener>>>>,
}

impl EventDispatcher {
    /// Create an empty event dispatcher.
    pub fn new() -> Self {
        Self::default()
    }

    /// Register a listener to receive future voice events.
    pub fn register(&self, listener: Arc<dyn VoiceEventListener>) {
        if let Ok(mut guard) = self.listeners.write() {
            guard.push(listener);
        }
    }

    /// Dispatch an event to all registered listeners.
    pub fn dispatch(&self, event: &VoiceEvent) {
        let snapshot: Vec<Arc<dyn VoiceEventListener>> = match self.listeners.read() {
            Ok(guard) => guard.clone(),
            Err(_) => return,
        };
        for listener in snapshot {
            listener.on_event(event);
        }
    }
}

impl std::fmt::Debug for EventDispatcher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let count = self.listeners.read().map(|g| g.len()).unwrap_or(0);
        f.debug_struct("EventDispatcher")
            .field("listener_count", &count)
            .finish()
    }
}

/// Synchronous source of 20ms Opus-encoded audio frames for the voice pacer.
pub trait OpusFrameProvider: Send + 'static {
    /// Return the next 20ms Opus frame, or `None` if no audio is currently available.
    fn provide(&mut self) -> Option<Bytes>;
}
