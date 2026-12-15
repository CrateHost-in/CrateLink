use std::sync::atomic::{AtomicI64, AtomicU8, Ordering};
use std::sync::Arc;

use tokio::sync::{mpsc, watch};

use crate::error::VoiceError;
use crate::gateway::{decode_state, encode_state, perform_handshake, run_gateway_loop, GatewayCommand};
use crate::pacer::run_pacer;
use crate::types::{
    ConnectionState, EventDispatcher, OpusFrameProvider, VoiceEvent, VoiceServerInfo,
};

/// Active Discord voice gateway + UDP audio transport connection.
pub struct VoiceConnection {
    guild_id: u64,
    channel_id: u64,
    ssrc: u32,
    state: Arc<AtomicU8>,
    ping_ms: Arc<AtomicI64>,
    cmd_tx: mpsc::UnboundedSender<GatewayCommand>,
    shutdown_tx: watch::Sender<bool>,
}

impl VoiceConnection {
    /// Connect to Discord voice without an external [`EventDispatcher`].
    pub async fn connect(
        info: VoiceServerInfo,
        provider: impl OpusFrameProvider,
    ) -> Result<Self, VoiceError> {
        Self::connect_with_dispatcher(info, provider, EventDispatcher::new()).await
    }

    /// Connect to Discord voice and emit lifecycle events to `dispatcher`.
    pub async fn connect_with_dispatcher(
        info: VoiceServerInfo,
        provider: impl OpusFrameProvider,
        dispatcher: EventDispatcher,
    ) -> Result<Self, VoiceError> {
        let state = Arc::new(AtomicU8::new(encode_state(ConnectionState::Connecting)));
        dispatcher.dispatch(&VoiceEvent::StateChanged(ConnectionState::Connecting));

        let handshake = match perform_handshake(&info).await {
            Ok(out) => out,
            Err(err) => {
                state.store(encode_state(ConnectionState::Disconnected), Ordering::Release);
                dispatcher.dispatch(&VoiceEvent::StateChanged(ConnectionState::Disconnected));
                return Err(err);
            }
        };

        let ssrc = handshake.ssrc;
        let ready_ip = handshake.ip.clone();
        let ready_port = handshake.port;
        let ping_ms = Arc::new(AtomicI64::new(-1));
        let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
        let (shutdown_tx, shutdown_rx) = watch::channel(false);

        state.store(encode_state(ConnectionState::Connected), Ordering::Release);
        dispatcher.dispatch(&VoiceEvent::StateChanged(ConnectionState::Connected));
        dispatcher.dispatch(&VoiceEvent::GatewayReady {
            ssrc,
            ip: ready_ip,
            port: ready_port,
        });

        // Spawn 20ms Opus frame pacer task.
        tokio::spawn(run_pacer(
            provider,
            handshake.udp,
            handshake.encryptor,
            ssrc,
            shutdown_rx.clone(),
        ));

        // Spawn gateway heartbeat & control loop task.
        tokio::spawn(run_gateway_loop(
            handshake.ws,
            ssrc,
            handshake.heartbeat_interval_ms,
            handshake.last_seq,
            Arc::clone(&state),
            Arc::clone(&ping_ms),
            dispatcher,
            cmd_rx,
            shutdown_tx.clone(),
            shutdown_rx,
        ));

        Ok(Self {
            guild_id: info.guild_id,
            channel_id: info.channel_id,
            ssrc,
            state,
            ping_ms,
            cmd_tx,
            shutdown_tx,
        })
    }

    /// Notify Discord whether the bot is currently speaking (Gateway `op: 5`).
    pub fn set_speaking(&self, speaking: bool) {
        let _ = self.cmd_tx.send(GatewayCommand::SetSpeaking(speaking));
    }

    /// Disconnect from Discord voice and stop the gateway and pacer tasks.
    pub fn disconnect(&self) {
        self.state
            .store(encode_state(ConnectionState::Disconnected), Ordering::Release);
        let _ = self.shutdown_tx.send(true);
    }

    /// Current connection state.
    pub fn state(&self) -> ConnectionState {
        decode_state(self.state.load(Ordering::Acquire))
    }

    /// Most recent gateway heartbeat round-trip latency in milliseconds, if available.
    pub fn ping(&self) -> Option<u64> {
        let val = self.ping_ms.load(Ordering::Relaxed);
        if val >= 0 {
            Some(val as u64)
        } else {
            None
        }
    }

    /// Guild ID associated with this connection.
    pub fn guild_id(&self) -> u64 {
        self.guild_id
    }

    /// Voice channel ID associated with this connection.
    pub fn channel_id(&self) -> u64 {
        self.channel_id
    }

    /// Assigned RTP synchronization source (SSRC) for this connection.
    pub fn ssrc(&self) -> u32 {
        self.ssrc
    }
}

impl Drop for VoiceConnection {
    fn drop(&mut self) {
        self.disconnect();
    }
}
