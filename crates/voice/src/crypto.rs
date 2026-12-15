use aes_gcm::aead::{AeadInPlace, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce as AesNonce};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use rand::RngCore;
use xsalsa20poly1305::XSalsa20Poly1305;

use crate::error::VoiceError;

/// RTP header size in bytes (version 2, no CSRC, no header extension).
pub const RTP_HEADER_LEN: usize = 12;
/// RTP payload type for Opus audio in Discord voice.
pub const OPUS_PAYLOAD_TYPE: u8 = 0x78; // 120
/// 20 ms of 48 kHz audio = 960 samples per channel.
pub const OPUS_FRAME_SAMPLES: u32 = 960;
/// 5 frames of Opus silence sent when transitioning from audio to silence.
pub const OPUS_SILENCE_FRAME: [u8; 3] = [0xF8, 0xFF, 0xFE];

/// Supported Discord voice transport encryption modes in preference order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EncryptionMode {
    AeadXChaCha20Poly1305RtpSize,
    AeadAes256GcmRtpSize,
    XSalsa20Poly1305Lite,
    XSalsa20Poly1305Suffix,
    XSalsa20Poly1305,
}

impl EncryptionMode {
    /// Wire name expected by Discord Voice Gateway `op: 1` (`SELECT_PROTOCOL`).
    pub fn as_str(self) -> &'static str {
        match self {
            Self::AeadXChaCha20Poly1305RtpSize => "aead_xchacha20_poly1305_rtpsize",
            Self::AeadAes256GcmRtpSize => "aead_aes256_gcm_rtpsize",
            Self::XSalsa20Poly1305Lite => "xsalsa20_poly1305_lite",
            Self::XSalsa20Poly1305Suffix => "xsalsa20_poly1305_suffix",
            Self::XSalsa20Poly1305 => "xsalsa20_poly1305",
        }
    }

    /// Parse a Discord encryption mode string.
    pub fn from_wire(mode: &str) -> Option<Self> {
        match mode {
            "aead_xchacha20_poly1305_rtpsize" => Some(Self::AeadXChaCha20Poly1305RtpSize),
            "aead_aes256_gcm_rtpsize" => Some(Self::AeadAes256GcmRtpSize),
            "xsalsa20_poly1305_lite" => Some(Self::XSalsa20Poly1305Lite),
            "xsalsa20_poly1305_suffix" => Some(Self::XSalsa20Poly1305Suffix),
            "xsalsa20_poly1305" => Some(Self::XSalsa20Poly1305),
            _ => None,
        }
    }

    /// Choose the best supported encryption mode from the server's `modes` list.
    pub fn negotiate(offered: &[String]) -> Result<Self, VoiceError> {
        const PRIORITY: &[EncryptionMode] = &[
            EncryptionMode::AeadXChaCha20Poly1305RtpSize,
            EncryptionMode::AeadAes256GcmRtpSize,
            EncryptionMode::XSalsa20Poly1305Lite,
            EncryptionMode::XSalsa20Poly1305Suffix,
            EncryptionMode::XSalsa20Poly1305,
        ];
        for candidate in PRIORITY {
            if offered.iter().any(|m| m == candidate.as_str()) {
                return Ok(*candidate);
            }
        }
        Err(VoiceError::UnsupportedEncryptionMode(offered.to_vec()))
    }
}

/// Build a 12-byte RTP header for an Opus audio frame.
#[inline]
pub fn build_rtp_header(sequence: u16, timestamp: u32, ssrc: u32) -> [u8; RTP_HEADER_LEN] {
    let mut header = [0u8; RTP_HEADER_LEN];
    header[0] = 0x80; // Version 2, no padding, no extension, 0 CSRC
    header[1] = OPUS_PAYLOAD_TYPE;
    header[2..4].copy_from_slice(&sequence.to_be_bytes());
    header[4..8].copy_from_slice(&timestamp.to_be_bytes());
    header[8..12].copy_from_slice(&ssrc.to_be_bytes());
    header
}

enum CipherImpl {
    XChaCha20(Box<XChaCha20Poly1305>),
    Aes256Gcm(Box<Aes256Gcm>),
    XSalsa20(Box<XSalsa20Poly1305>),
}

/// Zero-allocation RTP packet encryptor using pre-initialized Discord voice ciphers.
pub struct PacketEncryptor {
    mode: EncryptionMode,
    cipher: CipherImpl,
    nonce_counter: u32,
}

impl PacketEncryptor {
    /// Create a new encryptor from the negotiated mode and 32-byte `secret_key`.
    pub fn new(mode: EncryptionMode, key: [u8; 32]) -> Self {
        let cipher = match mode {
            EncryptionMode::AeadXChaCha20Poly1305RtpSize => {
                CipherImpl::XChaCha20(Box::new(XChaCha20Poly1305::new((&key).into())))
            }
            EncryptionMode::AeadAes256GcmRtpSize => {
                CipherImpl::Aes256Gcm(Box::new(Aes256Gcm::new((&key).into())))
            }
            EncryptionMode::XSalsa20Poly1305Lite
            | EncryptionMode::XSalsa20Poly1305Suffix
            | EncryptionMode::XSalsa20Poly1305 => {
                CipherImpl::XSalsa20(Box::new(XSalsa20Poly1305::new((&key).into())))
            }
        };
        Self {
            mode,
            cipher,
            nonce_counter: 0,
        }
    }

    /// Active encryption mode.
    pub fn mode(&self) -> EncryptionMode {
        self.mode
    }

    /// Build and encrypt an RTP UDP datagram into a newly allocated `Vec<u8>`.
    pub fn encrypt_rtp(
        &mut self,
        sequence: u16,
        timestamp: u32,
        ssrc: u32,
        opus_frame: &[u8],
    ) -> Result<Vec<u8>, VoiceError> {
        let mut out = Vec::with_capacity(RTP_HEADER_LEN + opus_frame.len() + 40);
        self.encrypt_rtp_into(sequence, timestamp, ssrc, opus_frame, &mut out)?;
        Ok(out)
    }

    /// Build and encrypt an RTP UDP datagram in-place into `out`, reusing its capacity
    /// for zero-allocation 20 ms pacing.
    pub fn encrypt_rtp_into(
        &mut self,
        sequence: u16,
        timestamp: u32,
        ssrc: u32,
        opus_frame: &[u8],
        out: &mut Vec<u8>,
    ) -> Result<(), VoiceError> {
        out.clear();
        let header = build_rtp_header(sequence, timestamp, ssrc);
        out.extend_from_slice(&header);

        let seq_nonce = match self.mode {
            EncryptionMode::AeadXChaCha20Poly1305RtpSize
            | EncryptionMode::AeadAes256GcmRtpSize
            | EncryptionMode::XSalsa20Poly1305Lite => self.next_nonce(),
            EncryptionMode::XSalsa20Poly1305Suffix | EncryptionMode::XSalsa20Poly1305 => [0u8; 4],
        };

        match (self.mode, &self.cipher) {
            (EncryptionMode::AeadXChaCha20Poly1305RtpSize, CipherImpl::XChaCha20(cipher)) => {
                out.extend_from_slice(opus_frame);
                let mut nonce = [0u8; 24];
                nonce[..4].copy_from_slice(&seq_nonce);

                let tag = cipher
                    .encrypt_in_place_detached(
                        XNonce::from_slice(&nonce),
                        &header,
                        &mut out[RTP_HEADER_LEN..],
                    )
                    .map_err(|e| VoiceError::Crypto(format!("xchacha20 encrypt: {e}")))?;

                out.extend_from_slice(&tag);
                out.extend_from_slice(&seq_nonce);
            }
            (EncryptionMode::AeadAes256GcmRtpSize, CipherImpl::Aes256Gcm(cipher)) => {
                out.extend_from_slice(opus_frame);
                let mut nonce = [0u8; 12];
                nonce[..4].copy_from_slice(&seq_nonce);

                let tag = cipher
                    .encrypt_in_place_detached(
                        AesNonce::from_slice(&nonce),
                        &header,
                        &mut out[RTP_HEADER_LEN..],
                    )
                    .map_err(|e| VoiceError::Crypto(format!("aes256-gcm encrypt: {e}")))?;

                out.extend_from_slice(&tag);
                out.extend_from_slice(&seq_nonce);
            }
            (EncryptionMode::XSalsa20Poly1305Lite, CipherImpl::XSalsa20(cipher)) => {
                // NaCl secretbox wire format places the 16-byte Poly1305 tag before ciphertext.
                let tag_start = out.len();
                out.resize(tag_start + 16, 0);
                out.extend_from_slice(opus_frame);

                let mut nonce = [0u8; 24];
                nonce[..4].copy_from_slice(&seq_nonce);

                let tag = cipher
                    .encrypt_in_place_detached((&nonce).into(), &[], &mut out[tag_start + 16..])
                    .map_err(|e| VoiceError::Crypto(format!("xsalsa20-lite encrypt: {e}")))?;

                out[tag_start..tag_start + 16].copy_from_slice(&tag);
                out.extend_from_slice(&seq_nonce);
            }
            (EncryptionMode::XSalsa20Poly1305Suffix, CipherImpl::XSalsa20(cipher)) => {
                let tag_start = out.len();
                out.resize(tag_start + 16, 0);
                out.extend_from_slice(opus_frame);

                let mut nonce = [0u8; 24];
                rand::thread_rng().fill_bytes(&mut nonce);

                let tag = cipher
                    .encrypt_in_place_detached((&nonce).into(), &[], &mut out[tag_start + 16..])
                    .map_err(|e| VoiceError::Crypto(format!("xsalsa20-suffix encrypt: {e}")))?;

                out[tag_start..tag_start + 16].copy_from_slice(&tag);
                out.extend_from_slice(&nonce);
            }
            (EncryptionMode::XSalsa20Poly1305, CipherImpl::XSalsa20(cipher)) => {
                let tag_start = out.len();
                out.resize(tag_start + 16, 0);
                out.extend_from_slice(opus_frame);

                let mut nonce = [0u8; 24];
                nonce[..RTP_HEADER_LEN].copy_from_slice(&header);

                let tag = cipher
                    .encrypt_in_place_detached((&nonce).into(), &[], &mut out[tag_start + 16..])
                    .map_err(|e| VoiceError::Crypto(format!("xsalsa20 encrypt: {e}")))?;

                out[tag_start..tag_start + 16].copy_from_slice(&tag);
            }
            _ => unreachable!("mode and cipher always match"),
        }

        Ok(())
    }

    #[inline]
    fn next_nonce(&mut self) -> [u8; 4] {
        self.nonce_counter = self.nonce_counter.wrapping_add(1);
        self.nonce_counter.to_be_bytes()
    }
}

#[cfg(test)]
mod tests {
    use aes_gcm::aead::{Aead, Payload};

    use super::*;

    #[test]
    fn negotiate_prefers_aead_xchacha20() {
        let offered = vec![
            "xsalsa20_poly1305".to_string(),
            "aead_aes256_gcm_rtpsize".to_string(),
            "aead_xchacha20_poly1305_rtpsize".to_string(),
        ];
        assert_eq!(
            EncryptionMode::negotiate(&offered).unwrap(),
            EncryptionMode::AeadXChaCha20Poly1305RtpSize
        );
    }

    #[test]
    fn negotiate_rejects_unknown_modes() {
        let offered = vec!["unknown_cipher".to_string()];
        assert!(EncryptionMode::negotiate(&offered).is_err());
    }

    #[test]
    fn roundtrip_aead_xchacha20_rtpsize() {
        let key = [0x42u8; 32];
        let mut enc = PacketEncryptor::new(EncryptionMode::AeadXChaCha20Poly1305RtpSize, key);
        let opus = b"\xfc\xff\xfe\x01\x02\x03";
        let mut scratch = Vec::with_capacity(1500);
        enc.encrypt_rtp_into(7, 6720, 0x11223344, opus, &mut scratch)
            .unwrap();

        assert_eq!(&scratch[..2], &[0x80, OPUS_PAYLOAD_TYPE]);
        let (header, rest) = scratch.split_at(RTP_HEADER_LEN);
        let (ciphertext, nonce_suffix) = rest.split_at(rest.len() - 4);
        let mut nonce = [0u8; 24];
        nonce[..4].copy_from_slice(nonce_suffix);

        let cipher = XChaCha20Poly1305::new((&key).into());
        let plain = cipher
            .decrypt(
                XNonce::from_slice(&nonce),
                Payload {
                    msg: ciphertext,
                    aad: header,
                },
            )
            .unwrap();
        assert_eq!(plain, opus);
    }

    #[test]
    fn roundtrip_aead_aes256_gcm_rtpsize() {
        let key = [0x24u8; 32];
        let mut enc = PacketEncryptor::new(EncryptionMode::AeadAes256GcmRtpSize, key);
        let opus = b"opus-frame";
        let pkt = enc.encrypt_rtp(1, 960, 12345, opus).unwrap();

        let (header, rest) = pkt.split_at(RTP_HEADER_LEN);
        let (ciphertext, nonce_suffix) = rest.split_at(rest.len() - 4);
        let mut nonce = [0u8; 12];
        nonce[..4].copy_from_slice(nonce_suffix);

        let cipher = Aes256Gcm::new((&key).into());
        let plain = cipher
            .decrypt(
                AesNonce::from_slice(&nonce),
                Payload {
                    msg: ciphertext,
                    aad: header,
                },
            )
            .unwrap();
        assert_eq!(plain, opus);
    }

    #[test]
    fn roundtrip_xsalsa20_modes() {
        let key = [0x99u8; 32];
        let opus = b"hello-discord-voice";

        for mode in [
            EncryptionMode::XSalsa20Poly1305,
            EncryptionMode::XSalsa20Poly1305Suffix,
            EncryptionMode::XSalsa20Poly1305Lite,
        ] {
            let mut enc = PacketEncryptor::new(mode, key);
            let pkt = enc.encrypt_rtp(42, 42 * 960, 999, opus).unwrap();
            let (header, rest) = pkt.split_at(RTP_HEADER_LEN);
            let cipher = XSalsa20Poly1305::new((&key).into());

            let plain = match mode {
                EncryptionMode::XSalsa20Poly1305 => {
                    let mut nonce = [0u8; 24];
                    nonce[..RTP_HEADER_LEN].copy_from_slice(header);
                    cipher.decrypt((&nonce).into(), rest).unwrap()
                }
                EncryptionMode::XSalsa20Poly1305Suffix => {
                    let (ct, n) = rest.split_at(rest.len() - 24);
                    cipher.decrypt(n.into(), ct).unwrap()
                }
                EncryptionMode::XSalsa20Poly1305Lite => {
                    let (ct, n) = rest.split_at(rest.len() - 4);
                    let mut nonce = [0u8; 24];
                    nonce[..4].copy_from_slice(n);
                    cipher.decrypt((&nonce).into(), ct).unwrap()
                }
                _ => unreachable!(),
            };
            assert_eq!(plain, opus);
        }
    }
}
