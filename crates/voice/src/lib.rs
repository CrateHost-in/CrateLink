//! Discord Voice Gateway (v8), UDP IP discovery, RTP packet encryption,
//! and 20 ms Opus frame pacing.

pub mod connection;
pub mod crypto;
pub mod error;
pub mod gateway;
pub mod pacer;
pub mod types;
pub mod udp;

pub use connection::VoiceConnection;
pub use crypto::{EncryptionMode, PacketEncryptor};
pub use error::VoiceError;
pub use types::{
    ConnectionState, EventDispatcher, OpusFrameProvider, VoiceEvent, VoiceEventListener,
    VoiceServerInfo,
};
