use std::sync::atomic::{AtomicI64, AtomicU8, Ordering};
use std::sync::Arc;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use tokio::net::TcpStream;
use tokio::sync::{mpsc, watch};
use tokio::time::{Instant, MissedTickBehavior};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

use crate::crypto::{EncryptionMode, PacketEncryptor};
use crate::error::VoiceError;
use crate::types::{ConnectionState, EventDispatcher, VoiceEvent, VoiceServerInfo};
use crate::udp::VoiceUdpTransport;

type WsStream = WebSocketStream<MaybeTlsStream<TcpStream>>;

pub enum GatewayCommand {
    SetSpeaking(bool),
}

pub struct HandshakeOutput {
    pub ws: WsStream,
    pub ssrc: u32,
    pub ip: String,
    pub port: u16,
    pub heartbeat_interval_ms: u64,
    pub udp: VoiceUdpTransport,
    pub encryptor: PacketEncryptor,
    pub last_seq: i64,
}

/// Normalize a Discord voice endpoint into a `wss://host/?v=8` URL.
pub fn normalize_gateway_url(endpoint: &str) -> Result<String, VoiceError> {
    let trimmed = endpoint.trim();
    if trimmed.is_empty() {
        return Err(VoiceError::InvalidEndpoint("endpoint is empty".to_string()));
    }
    let without_scheme = trimmed
        .strip_prefix("wss://")
        .or_else(|| trimmed.strip_prefix("ws://"))
        .unwrap_or(trimmed);
    let host = without_scheme.split('/').next().unwrap_or("").trim();
    if host.is_empty() {
        return Err(VoiceError::InvalidEndpoint(endpoint.to_string()));
    }
    Ok(format!("wss://{host}/?v=8"))
}

/// Perform the full Discord Voice Gateway v8 + UDP IP Discovery handshake.
#[allow(deprecated)]
pub async fn perform_handshake(info: &VoiceServerInfo) -> Result<HandshakeOutput, VoiceError> {
    let _ = rustls::crypto::ring::default_provider().install_default();

    let url = normalize_gateway_url(&info.endpoint)?;
    let (mut ws, _) = tokio_tungstenite::connect_async(&url)
        .await
        .map_err(|e| VoiceError::Gateway(format!("WebSocket connect to {url} failed: {e}")))?;

    let mut last_seq: i64 = -1;

    // 1. Wait for op: 8 Hello
    let hello = recv_gateway_json(&mut ws, &mut last_seq).await?;
    let op = hello.get("op").and_then(Value::as_u64);
    if op != Some(8) {
        return Err(VoiceError::Gateway(format!(
            "expected op 8 Hello, got op {op:?}"
        )));
    }
    let heartbeat_interval_ms = hello
        .get("d")
        .and_then(|d| d.get("heartbeat_interval"))
        .and_then(Value::as_u64)
        .unwrap_or(13750);

    // 2. Send op: 0 Identify
    let identify = json!({
        "op": 0,
        "d": {
            "server_id": info.guild_id.to_string(),
            "user_id": info.user_id.to_string(),
            "session_id": info.session_id,
            "token": info.token,
        }
    });
    ws.send(Message::Text(identify.to_string().into()))
        .await
        .map_err(|e| VoiceError::Gateway(format!("failed to send Identify: {e}")))?;

    // 3. Wait for op: 2 Ready
    let ready = loop {
        let msg = recv_gateway_json(&mut ws, &mut last_seq).await?;
        match msg.get("op").and_then(Value::as_u64) {
            Some(2) => break msg,
            Some(8) | Some(6) => continue,
            other => {
                tracing::debug!(op = ?other, "ignoring gateway op while waiting for Ready");
            }
        }
    };

    let d = ready
        .get("d")
        .ok_or_else(|| VoiceError::Gateway("Ready payload missing 'd'".to_string()))?;
    let ssrc = d
        .get("ssrc")
        .and_then(Value::as_u64)
        .ok_or_else(|| VoiceError::Gateway("Ready missing 'ssrc'".to_string()))? as u32;
    let ip = d
        .get("ip")
        .and_then(Value::as_str)
        .ok_or_else(|| VoiceError::Gateway("Ready missing 'ip'".to_string()))?
        .to_string();
    let port = d
        .get("port")
        .and_then(Value::as_u64)
        .ok_or_else(|| VoiceError::Gateway("Ready missing 'port'".to_string()))? as u16;
    let modes: Vec<String> = d
        .get("modes")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(ToString::to_string))
                .collect()
        })
        .unwrap_or_default();

    // 4. UDP connect + Discord IP Discovery
    let (udp, external_ip, external_port) =
        VoiceUdpTransport::connect_and_discover(&ip, port, ssrc).await?;
    let selected_mode = EncryptionMode::negotiate(&modes)?;

    // 5. Send op: 1 Select Protocol
    let select_protocol = json!({
        "op": 1,
        "d": {
            "protocol": "udp",
            "data": {
                "address": external_ip,
                "port": external_port,
                "mode": selected_mode.as_str(),
            }
        }
    });
    ws.send(Message::Text(select_protocol.to_string().into()))
        .await
        .map_err(|e| VoiceError::Gateway(format!("failed to send Select Protocol: {e}")))?;

    // 6. Wait for op: 4 Session Description
    let session_desc = loop {
        let msg = recv_gateway_json(&mut ws, &mut last_seq).await?;
        match msg.get("op").and_then(Value::as_u64) {
            Some(4) => break msg,
            Some(6) | Some(5) | Some(12) | Some(13) | Some(14) | Some(18) | Some(20) => continue,
            other => {
                tracing::debug!(op = ?other, "ignoring gateway op while waiting for Session Description");
            }
        }
    };

    let sd = session_desc
        .get("d")
        .ok_or_else(|| VoiceError::Gateway("Session Description missing 'd'".to_string()))?;
    let mode_str = sd
        .get("mode")
        .and_then(Value::as_str)
        .unwrap_or_else(|| selected_mode.as_str());
    let active_mode = EncryptionMode::from_wire(mode_str).unwrap_or(selected_mode);

    let key_arr = sd
        .get("secret_key")
        .and_then(Value::as_array)
        .ok_or_else(|| VoiceError::Gateway("Session Description missing 'secret_key'".to_string()))?;
    if key_arr.len() != 32 {
        return Err(VoiceError::Gateway(format!(
            "invalid secret_key length: {} (expected 32)",
            key_arr.len()
        )));
    }
    let mut secret_key = [0u8; 32];
    for (idx, val) in key_arr.iter().enumerate() {
        secret_key[idx] = val.as_u64().unwrap_or(0) as u8;
    }

    let encryptor = PacketEncryptor::new(active_mode, secret_key);

    Ok(HandshakeOutput {
        ws,
        ssrc,
        ip,
        port,
        heartbeat_interval_ms,
        udp,
        encryptor,
        last_seq,
    })
}

async fn recv_gateway_json(ws: &mut WsStream, last_seq: &mut i64) -> Result<Value, VoiceError> {
    while let Some(item) = ws.next().await {
        let msg = item.map_err(|e| VoiceError::Gateway(format!("WebSocket read error: {e}")))?;
        match msg {
            Message::Text(text) => {
                let val: Value = serde_json::from_str(&text)
                    .map_err(|e| VoiceError::Gateway(format!("invalid JSON from gateway: {e}")))?;
                if let Some(seq) = val.get("seq").and_then(Value::as_i64) {
                    *last_seq = seq;
                }
                return Ok(val);
            }
            Message::Close(frame) => {
                let (code, reason) = frame
                    .map(|f| (f.code.into(), f.reason.to_string()))
                    .unwrap_or((1000, String::new()));
                return Err(VoiceError::GatewayClosed { code, reason });
            }
            Message::Ping(payload) => {
                let _ = ws.send(Message::Pong(payload)).await;
            }
            Message::Pong(_) | Message::Binary(_) | Message::Frame(_) => continue,
        }
    }
    Err(VoiceError::GatewayClosed {
        code: 1006,
        reason: "unexpected EOF during handshake".to_string(),
    })
}

/// Run the background gateway heartbeat, command, and event loop.
#[allow(clippy::too_many_arguments)]
pub async fn run_gateway_loop(
    mut ws: WsStream,
    ssrc: u32,
    heartbeat_interval_ms: u64,
    mut last_seq: i64,
    state: Arc<AtomicU8>,
    ping_ms: Arc<AtomicI64>,
    dispatcher: EventDispatcher,
    mut cmd_rx: mpsc::UnboundedReceiver<GatewayCommand>,
    shutdown_tx: watch::Sender<bool>,
    mut shutdown_rx: watch::Receiver<bool>,
) {
    let interval_dur = Duration::from_millis(heartbeat_interval_ms.max(1000));
    let mut hb_interval = tokio::time::interval(interval_dur);
    hb_interval.set_missed_tick_behavior(MissedTickBehavior::Delay);
    // Consume immediate first tick so we wait one interval (or send first heartbeat quickly).
    hb_interval.tick().await;

    let mut pending_heartbeat: Option<(u64, Instant)> = None;
    let mut hb_nonce: u64 = 1;

    loop {
        tokio::select! {
            biased;
            changed = shutdown_rx.changed() => {
                if changed.is_err() || *shutdown_rx.borrow() {
                    let _ = ws.close(None).await;
                    set_state(&state, ConnectionState::Disconnected, &dispatcher);
                    return;
                }
            }
            Some(cmd) = cmd_rx.recv() => {
                match cmd {
                    GatewayCommand::SetSpeaking(speaking) => {
                        let payload = json!({
                            "op": 5,
                            "d": {
                                "speaking": if speaking { 1 } else { 0 },
                                "delay": 0,
                                "ssrc": ssrc,
                            }
                        });
                        if let Err(err) = ws.send(Message::Text(payload.to_string().into())).await {
                            tracing::debug!(error = %err, "failed to send speaking payload");
                        }
                    }
                }
            }
            _ = hb_interval.tick() => {
                hb_nonce = hb_nonce.wrapping_add(1);
                let hb = json!({
                    "op": 3,
                    "d": {
                        "t": hb_nonce,
                        "seq_ack": last_seq,
                    }
                });
                pending_heartbeat = Some((hb_nonce, Instant::now()));
                if let Err(err) = ws.send(Message::Text(hb.to_string().into())).await {
                    tracing::warn!(error = %err, "voice gateway heartbeat send failed");
                    set_state(&state, ConnectionState::Disconnected, &dispatcher);
                    let _ = shutdown_tx.send(true);
                    dispatcher.dispatch(&VoiceEvent::GatewayClosed {
                        code: 1006,
                        reason: format!("heartbeat send failed: {err}"),
                        by_remote: true,
                    });
                    return;
                }
            }
            incoming = ws.next() => {
                match incoming {
                    Some(Ok(Message::Text(text))) => {
                        if let Ok(val) = serde_json::from_str::<Value>(&text) {
                            if let Some(seq) = val.get("seq").and_then(Value::as_i64) {
                                last_seq = seq;
                            }
                            match val.get("op").and_then(Value::as_u64) {
                                Some(6) => {
                                    // Heartbeat ACK
                                    if let Some((sent_nonce, sent_at)) = pending_heartbeat.take() {
                                        let ack_t = val
                                            .get("d")
                                            .and_then(|d| d.get("t").or(Some(d)))
                                            .and_then(Value::as_u64);
                                        if ack_t.is_none() || ack_t == Some(sent_nonce) {
                                            let rtt = sent_at.elapsed().as_millis() as i64;
                                            ping_ms.store(rtt, Ordering::Relaxed);
                                        }
                                    }
                                }
                                Some(5) => {
                                    if let Some(d) = val.get("d") {
                                        let user_id = d
                                            .get("user_id")
                                            .and_then(Value::as_str)
                                            .and_then(|s| s.parse::<u64>().ok())
                                            .unwrap_or(0);
                                        let peer_ssrc = d.get("ssrc").and_then(Value::as_u64).unwrap_or(0) as u32;
                                        let speaking = d.get("speaking").and_then(Value::as_u64).unwrap_or(0) as u32;
                                        dispatcher.dispatch(&VoiceEvent::Speaking {
                                            user_id,
                                            ssrc: peer_ssrc,
                                            speaking,
                                        });
                                    }
                                }
                                Some(9) => {
                                    dispatcher.dispatch(&VoiceEvent::GatewayResumed);
                                }
                                _ => {}
                            }
                        }
                    }
                    Some(Ok(Message::Ping(payload))) => {
                        let _ = ws.send(Message::Pong(payload)).await;
                    }
                    Some(Ok(Message::Close(frame))) => {
                        let (code, reason) = frame
                            .map(|f| (f.code.into(), f.reason.to_string()))
                            .unwrap_or((1000, String::new()));
                        set_state(&state, ConnectionState::Disconnected, &dispatcher);
                        let _ = shutdown_tx.send(true);
                        dispatcher.dispatch(&VoiceEvent::GatewayClosed {
                            code,
                            reason,
                            by_remote: true,
                        });
                        return;
                    }
                    Some(Ok(_)) => {}
                    Some(Err(err)) => {
                        set_state(&state, ConnectionState::Disconnected, &dispatcher);
                        let _ = shutdown_tx.send(true);
                        dispatcher.dispatch(&VoiceEvent::GatewayClosed {
                            code: 1006,
                            reason: err.to_string(),
                            by_remote: true,
                        });
                        return;
                    }
                    None => {
                        set_state(&state, ConnectionState::Disconnected, &dispatcher);
                        let _ = shutdown_tx.send(true);
                        dispatcher.dispatch(&VoiceEvent::GatewayClosed {
                            code: 1006,
                            reason: "gateway stream ended".to_string(),
                            by_remote: true,
                        });
                        return;
                    }
                }
            }
        }
    }
}

pub fn encode_state(state: ConnectionState) -> u8 {
    match state {
        ConnectionState::Disconnected => 0,
        ConnectionState::Connecting => 1,
        ConnectionState::Connected => 2,
        ConnectionState::Reconnecting => 3,
    }
}

pub fn decode_state(val: u8) -> ConnectionState {
    match val {
        1 => ConnectionState::Connecting,
        2 => ConnectionState::Connected,
        3 => ConnectionState::Reconnecting,
        _ => ConnectionState::Disconnected,
    }
}

fn set_state(state: &AtomicU8, next: ConnectionState, dispatcher: &EventDispatcher) {
    let encoded = encode_state(next);
    let prev = state.swap(encoded, Ordering::AcqRel);
    if prev != encoded {
        dispatcher.dispatch(&VoiceEvent::StateChanged(next));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_gateway_url_variants() {
        assert_eq!(
            normalize_gateway_url("us-east1234.discord.media").unwrap(),
            "wss://us-east1234.discord.media/?v=8"
        );
        assert_eq!(
            normalize_gateway_url("wss://eu-west1.discord.media:443/").unwrap(),
            "wss://eu-west1.discord.media:443/?v=8"
        );
        assert!(normalize_gateway_url("   ").is_err());
    }
}
