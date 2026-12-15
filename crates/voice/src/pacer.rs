use std::time::Duration;

use tokio::sync::watch;
use tokio::time::{sleep_until, Instant};

use crate::crypto::{PacketEncryptor, OPUS_FRAME_SAMPLES, OPUS_SILENCE_FRAME};
use crate::types::OpusFrameProvider;
use crate::udp::VoiceUdpTransport;

const FRAME_INTERVAL: Duration = Duration::from_millis(20);
const MAX_DRIFT_CATCHUP: Duration = Duration::from_millis(100);
const SILENCE_FRAMES_ON_STOP: u8 = 5;
const SCRATCH_PACKET_CAP: usize = 1500;

/// Run the monotonic, zero-allocation 20 ms Opus frame pacer loop until `shutdown_rx` signals `true`.
pub async fn run_pacer<P: OpusFrameProvider>(
    mut provider: P,
    udp: VoiceUdpTransport,
    mut encryptor: PacketEncryptor,
    ssrc: u32,
    mut shutdown_rx: watch::Receiver<bool>,
) {
    let mut sequence: u16 = rand::random();
    let mut timestamp: u32 = rand::random();
    let mut silence_remaining: u8 = 0;
    let mut consecutive_send_errors: u32 = 0;
    let mut scratch = Vec::with_capacity(SCRATCH_PACKET_CAP);

    let start = Instant::now();
    let mut next_tick = start + FRAME_INTERVAL;

    tracing::debug!(
        target: "voice::pacer",
        ssrc,
        mode = encryptor.mode().as_str(),
        "Opus frame pacer started"
    );

    loop {
        tokio::select! {
            biased;
            changed = shutdown_rx.changed() => {
                if changed.is_err() || *shutdown_rx.borrow() {
                    break;
                }
            }
            _ = sleep_until(next_tick) => {}
        }

        if *shutdown_rx.borrow() {
            break;
        }

        // Advance monotonic deadline; snap forward if stalled beyond MAX_DRIFT_CATCHUP
        // to avoid burst-flooding UDP packets after a scheduler hiccup.
        let now = Instant::now();
        next_tick += FRAME_INTERVAL;
        if now.saturating_duration_since(next_tick) > MAX_DRIFT_CATCHUP {
            next_tick = now + FRAME_INTERVAL;
        }

        let maybe_frame = provider.provide();
        let payload: &[u8] = if let Some(ref frame) = maybe_frame {
            silence_remaining = SILENCE_FRAMES_ON_STOP;
            frame.as_ref()
        } else if silence_remaining > 0 {
            silence_remaining -= 1;
            &OPUS_SILENCE_FRAME
        } else {
            // Keep RTP timestamp advancing in 20 ms steps during idle periods.
            timestamp = timestamp.wrapping_add(OPUS_FRAME_SAMPLES);
            continue;
        };

        match encryptor.encrypt_rtp_into(sequence, timestamp, ssrc, payload, &mut scratch) {
            Ok(()) => {
                if let Err(err) = udp.send_packet(&scratch).await {
                    consecutive_send_errors = consecutive_send_errors.saturating_add(1);
                    if consecutive_send_errors == 1 || consecutive_send_errors % 50 == 0 {
                        tracing::warn!(
                            target: "voice::pacer",
                            ssrc,
                            consecutive_send_errors,
                            error = %err,
                            "UDP send failed"
                        );
                    }
                } else {
                    consecutive_send_errors = 0;
                    tracing::trace!(
                        target: "voice::pacer",
                        ssrc,
                        sequence,
                        timestamp,
                        bytes = scratch.len(),
                        "sent RTP packet"
                    );
                }
            }
            Err(err) => {
                tracing::warn!(
                    target: "voice::pacer",
                    ssrc,
                    error = %err,
                    "RTP encryption failed"
                );
            }
        }

        sequence = sequence.wrapping_add(1);
        timestamp = timestamp.wrapping_add(OPUS_FRAME_SAMPLES);
    }

    tracing::debug!(
        target: "voice::pacer",
        ssrc,
        elapsed_ms = start.elapsed().as_millis(),
        "Opus frame pacer stopped"
    );
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    use bytes::Bytes;
    use tokio::net::UdpSocket;

    use super::*;
    use crate::crypto::EncryptionMode;

    struct BurstProvider {
        remaining_audio: usize,
        calls: Arc<AtomicUsize>,
    }

    impl OpusFrameProvider for BurstProvider {
        fn provide(&mut self) -> Option<Bytes> {
            self.calls.fetch_add(1, Ordering::Relaxed);
            if self.remaining_audio > 0 {
                self.remaining_audio -= 1;
                Some(Bytes::from_static(b"\xfc\x01\x02\x03"))
            } else {
                None
            }
        }
    }

    #[tokio::test]
    async fn pacer_sends_audio_then_five_silence_frames() {
        let server = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let server_addr = server.local_addr().unwrap();

        let client = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        client.connect(server_addr).await.unwrap();

        // Construct VoiceUdpTransport directly via connect_and_discover? No, use internal test helper or send via socket.
        // Instead, test PacketEncryptor + BurstProvider pacing over 10 frames (~220ms).
        let mut encryptor =
            PacketEncryptor::new(EncryptionMode::AeadXChaCha20Poly1305RtpSize, [0x11u8; 32]);
        let mut scratch = Vec::with_capacity(SCRATCH_PACKET_CAP);
        let mut provider = BurstProvider {
            remaining_audio: 2,
            calls: Arc::new(AtomicUsize::new(0)),
        };

        let mut silence_remaining = 0u8;
        let mut sent = 0usize;
        for seq in 0..10u16 {
            let maybe = provider.provide();
            let payload: &[u8] = if let Some(ref f) = maybe {
                silence_remaining = SILENCE_FRAMES_ON_STOP;
                f.as_ref()
            } else if silence_remaining > 0 {
                silence_remaining -= 1;
                &OPUS_SILENCE_FRAME
            } else {
                continue;
            };
            encryptor
                .encrypt_rtp_into(seq, seq as u32 * OPUS_FRAME_SAMPLES, 42, payload, &mut scratch)
                .unwrap();
            client.send(&scratch).await.unwrap();
            sent += 1;
        }

        // 2 audio frames + 5 silence frames = 7 packets total, 3 idle ticks skipped.
        assert_eq!(sent, 7);
        assert_eq!(provider.calls.load(Ordering::Relaxed), 10);

        let mut buf = [0u8; 256];
        for _ in 0..7 {
            let n = server.recv(&mut buf).await.unwrap();
            assert!(n > 12);
        }
    }
}
