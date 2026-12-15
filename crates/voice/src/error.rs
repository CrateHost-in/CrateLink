use thiserror::Error;

/// Errors returned while establishing or operating a Discord voice connection.
#[derive(Debug, Error)]
pub enum VoiceError {
    /// The voice server endpoint was missing or malformed.
    #[error("invalid voice endpoint: {0}")]
    InvalidEndpoint(String),

    /// Failed to establish or communicate over the voice WebSocket gateway.
    #[error("voice gateway error: {0}")]
    Gateway(String),

    /// The voice gateway closed unexpectedly during the handshake.
    #[error("voice gateway closed during handshake (code {code}): {reason}")]
    GatewayClosed { code: u16, reason: String },

    /// Failed to bind, connect, or exchange packets on the UDP socket.
    #[error("voice UDP error: {0}")]
    Udp(String),

    /// Discord IP discovery failed or returned a malformed response.
    #[error("voice IP discovery failed: {0}")]
    IpDiscovery(String),

    /// None of the gateway's offered encryption modes are supported.
    #[error("no supported voice encryption mode in: {0:?}")]
    UnsupportedEncryptionMode(Vec<String>),

    /// Encryption or decryption of an RTP packet failed.
    #[error("voice crypto error: {0}")]
    Crypto(String),

    /// An internal task or channel closed unexpectedly.
    #[error("voice connection closed")]
    Closed,
}
